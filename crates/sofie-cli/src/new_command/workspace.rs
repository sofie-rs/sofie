//! The cargo workspace an app's crates belong to: the one `sofie new app` writes for it, or
//! one enclosing the directory the app is made in.

use std::path::{Path, PathBuf};

use sofie_model::naming::relative_path;

use super::edits::{dependency_line_start, with_workspace_dependency, workspace_manifest};
use super::{framework_declaration, framework_source_in};
use crate::gen_command::{GenError, io_error};
use crate::source_edits::{toml_escaped, toml_table};

/// What a crate states itself when its workspace does not declare it for inheriting.
pub(super) const PACKAGE_DEFAULTS: [(&str, &str); 3] = [
    ("edition", "\"2024\""),
    ("version", "\"0.1.0\""),
    ("publish", "false"),
];

/// The framework crates every app's manifests inherit from the workspace.
const FRAMEWORK: [&str; 2] = ["sofie-framework", "sofie-cli"];

/// Canonical first: a relative directory such as `.` has no ancestors to search.
pub(super) fn owning_workspace(directory: &Path) -> Result<Option<PathBuf>, GenError> {
    let canonical = directory
        .canonicalize()
        .map_err(|source| io_error(directory, source))?;
    Ok(workspace_manifest(&canonical))
}

/// `directory` as the workspace's members name it, ending in `/`, or empty at the workspace root.
pub(super) fn member_prefix(workspace: &Path, directory: &Path) -> Result<String, GenError> {
    let canonical = directory
        .canonicalize()
        .map_err(|source| io_error(directory, source))?;
    let root = workspace.parent().unwrap_or(workspace);
    let relative = relative_path(root, &canonical).ok_or_else(|| {
        GenError::Usage(format!(
            "{} cannot name {} by a relative path",
            workspace.display(),
            canonical.display()
        ))
    })?;
    if relative.is_empty() {
        return Ok(relative);
    }
    Ok(relative + "/")
}

pub(super) fn package_section(name: &str, workspace: &str) -> String {
    let inherited = toml_table(workspace, "[workspace.package]")
        .map_or("", |(_, start, end)| &workspace[start..end]);
    let lines: Vec<String> = PACKAGE_DEFAULTS
        .iter()
        .map(|(key, value)| {
            if dependency_line_start(inherited, key).is_some() {
                format!("{key}.workspace = true\n")
            } else {
                format!("{key} = {value}\n")
            }
        })
        .collect();
    format!("[package]\nname = \"{name}\"\n{}", lines.concat())
}

pub(super) fn lints_section(workspace: &str) -> &'static str {
    let declares_lints = workspace
        .lines()
        .any(|line| line.trim_start().starts_with("[workspace.lints"));
    if declares_lints {
        "\n[lints]\nworkspace = true\n"
    } else {
        ""
    }
}

/// The enclosing workspace with the framework crates declared, a checkout's by a path relative
/// to it, and `members` listed after the ones it has.
pub(super) fn joined(
    workspace: &Path,
    text: &str,
    app_root: &str,
    members: &[String],
) -> Result<String, GenError> {
    if let Some((member, directory)) = member_taking(text, app_root) {
        // Excluding the directory would exclude the app's crates too, which `members` names only by glob.
        return Err(GenError::Usage(format!(
            "{} lists the member \"{member}\", which takes {directory} as a crate, but the app \
             makes that directory without a Cargo.toml and cargo would refuse the workspace; make \
             the app in a directory no member names",
            workspace.display()
        )));
    }
    let root = workspace.parent().unwrap_or(workspace);
    let declared = FRAMEWORK.iter().fold(text.to_owned(), |text, package| {
        let line = framework_declaration(package, &framework_source_in(package, root));
        let key = line.split(' ').next().unwrap_or_default();
        with_workspace_dependency(&text, key, &line).unwrap_or(text)
    });
    with_members(&declared, members).ok_or_else(|| {
        GenError::Usage(format!(
            "{} has no `members = [...]` list under `[workspace]` to add {} to",
            workspace.display(),
            members.join(", ")
        ))
    })
}

/// A member naming a directory the app makes without a manifest, and that directory.
fn member_taking(manifest: &str, app_root: &str) -> Option<(String, String)> {
    [
        app_root.to_owned(),
        format!("{app_root}/modules"),
        format!("{app_root}/app/src"),
    ]
    .into_iter()
    .find_map(|directory| Some((member_naming(manifest, &directory)?, directory)))
}

/// The member, a path or a glob as cargo expands one, that names `directory`.
fn member_naming(manifest: &str, directory: &str) -> Option<String> {
    members_list(manifest)?
        .members
        .into_iter()
        .find(|member| !member.is_empty() && path_matches(member, directory))
}

pub(super) fn lists_member(manifest: &str, member: &str) -> bool {
    members_list(manifest).is_some_and(|list| list.members.iter().any(|listed| listed == member))
}

fn path_matches(pattern: &str, path: &str) -> bool {
    let patterns: Vec<&str> = pattern.trim_end_matches('/').split('/').collect();
    let components: Vec<&str> = path.split('/').collect();
    patterns.len() == components.len()
        && patterns
            .iter()
            .zip(&components)
            .all(|(pattern, component)| component_matches(pattern.as_bytes(), component.as_bytes()))
}

fn component_matches(pattern: &[u8], name: &[u8]) -> bool {
    match (pattern.split_first(), name.split_first()) {
        (None, None) => true,
        (Some((b'*', rest)), _) => {
            component_matches(rest, name)
                || name
                    .split_first()
                    .is_some_and(|(_, name)| component_matches(pattern, name))
        }
        (Some((b'?', rest)), Some((_, name))) => component_matches(rest, name),
        (Some((expected, rest)), Some((found, name))) => {
            expected == found && component_matches(rest, name)
        }
        _ => false,
    }
}

/// The `members` array under `[workspace]`: where it opens and closes, its paths as cargo reads
/// them, and where a comma must go before another entry follows the last.
struct MembersList {
    open: usize,
    close: usize,
    members: Vec<String>,
    comma_needed_at: Option<usize>,
}

fn members_list(manifest: &str) -> Option<MembersList> {
    let (_, body_start, body_end) = toml_table(manifest, "[workspace]")?;
    let body = &manifest[body_start..body_end];
    let key = dependency_line_start(body, "members")?;
    let open = body_start + key + body[key..].find('[')?;
    let mut members = Vec::new();
    let mut comma_needed_at = None;
    let mut at = open + 1;
    while let Some(&byte) = manifest.as_bytes().get(at) {
        match byte {
            b']' => {
                return Some(MembersList {
                    open,
                    close: at,
                    members,
                    comma_needed_at,
                });
            }
            b'#' => at += manifest[at..].find('\n')?,
            b',' => comma_needed_at = None,
            b'"' | b'\'' => {
                let end = at + 1 + manifest[at + 1..].find(char::from(byte))?;
                members.push(normalized(&manifest[at + 1..end]));
                comma_needed_at = Some(end + 1);
                at = end;
            }
            _ => {}
        }
        at += 1;
    }
    None
}

fn normalized(member: &str) -> String {
    let mut member = member;
    while let Some(rest) = member.strip_prefix("./") {
        member = rest;
    }
    member.trim_end_matches('/').to_owned()
}

/// Adds each of `members` the list lacks, in its layout: one per line or all on one.
pub(super) fn with_members(manifest: &str, members: &[String]) -> Option<String> {
    let (_, body_start, body_end) = toml_table(manifest, "[workspace]")?;
    let body = &manifest[body_start..body_end];
    if dependency_line_start(body, "members").is_none() {
        let listed: Vec<String> = members.iter().map(|member| quoted(member)).collect();
        let line = format!("members = [{}]\n", listed.join(", "));
        return Some(format!(
            "{}{line}{}",
            &manifest[..body_start],
            &manifest[body_start..]
        ));
    }
    let list = members_list(manifest)?;
    let missing: Vec<String> = members
        .iter()
        .filter(|member| !list.members.contains(&normalized(member)))
        .map(|member| quoted(member))
        .collect();
    if missing.is_empty() {
        return Some(manifest.to_owned());
    }
    let listed = &manifest[list.open + 1..list.close];
    let entries_end = list.open + 1 + listed.trim_end().len();
    let entries = match list.comma_needed_at {
        Some(at) => format!("{},{}", &manifest[..at], &manifest[at..entries_end]),
        None => manifest[..entries_end].to_owned(),
    };
    let inserted = if listed.contains('\n') {
        let indent = listed
            .lines()
            .find(|line| !line.trim().is_empty())
            .map_or("    ", |line| &line[..line.len() - line.trim_start().len()]);
        let lines: Vec<String> = missing
            .iter()
            .map(|member| format!("\n{indent}{member},"))
            .collect();
        format!("{}\n", lines.concat())
    } else {
        let space = if listed.trim().is_empty() { "" } else { " " };
        format!("{space}{}", missing.join(", "))
    };
    Some(format!("{entries}{inserted}{}", &manifest[list.close..]))
}

fn quoted(member: &str) -> String {
    format!("\"{}\"", toml_escaped(member))
}

#[cfg(test)]
mod tests {
    use super::{member_naming, member_taking, package_section, with_members};

    fn members(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn members_join_a_list_in_its_own_layout() {
        let one_line = "[workspace]\nmembers = [\"app\", \"modules/*\"]\n";
        let per_line = "[workspace]\nresolver = \"3\"\nmembers = [\n    \"crates/*\",\n]\n\n[workspace.package]\n";

        assert_eq!(
            with_members(one_line, &members(&["modules/*/contract"])).unwrap(),
            "[workspace]\nmembers = [\"app\", \"modules/*\", \"modules/*/contract\"]\n"
        );
        assert_eq!(
            with_members(per_line, &members(&["demo/app", "crates/*"])).unwrap(),
            "[workspace]\nresolver = \"3\"\nmembers = [\n    \"crates/*\",\n    \"demo/app\",\n]\n\n[workspace.package]\n"
        );
        assert_eq!(
            with_members(
                "[workspace]\nmembers = [\n    './demo/app' # the demo\n]\n",
                &members(&["demo/app", "x/app"])
            )
            .unwrap(),
            "[workspace]\nmembers = [\n    './demo/app', # the demo\n    \"x/app\",\n]\n"
        );
        assert_eq!(
            with_members("[workspace]\n", &members(&["demo/app"])).unwrap(),
            "[workspace]\nmembers = [\"demo/app\"]\n"
        );
    }

    #[test]
    fn a_crate_inherits_only_what_its_workspace_declares() {
        let workspace = "[workspace]\n\n[workspace.package]\nedition = \"2024\"\n";

        assert_eq!(
            package_section("demo", workspace),
            "[package]\nname = \"demo\"\nedition.workspace = true\nversion = \"0.1.0\"\npublish = false\n"
        );
    }

    #[test]
    fn a_member_glob_taking_the_app_root_as_a_crate_is_found() {
        let workspace = "[workspace]\nmembers = [\n    \"crates/*\",\n    \"tools/c?i\",\n]\n";

        assert_eq!(
            member_naming(workspace, "crates/demo").as_deref(),
            Some("crates/*")
        );
        assert_eq!(
            member_naming(workspace, "tools/cli").as_deref(),
            Some("tools/c?i")
        );
        assert_eq!(member_naming(workspace, "crates/demo/app"), None);
        assert_eq!(member_naming(workspace, "demo"), None);
    }

    #[test]
    fn a_member_naming_a_directory_the_app_makes_without_a_manifest_is_found() {
        let workspace = "[workspace]\nmembers = [\n    './examples/*', # the demos [old]\n    \"tools/*/*\",\n]\n";
        let taking = |workspace, app_root| member_taking(workspace, app_root);

        assert_eq!(
            taking(workspace, "examples/demo"),
            Some(("examples/*".to_owned(), "examples/demo".to_owned()))
        );
        assert_eq!(
            taking(workspace, "tools/demo"),
            Some(("tools/*/*".to_owned(), "tools/demo/modules".to_owned()))
        );
        assert_eq!(
            taking("[workspace]\nmembers = [\"x/*/*/*\"]\n", "x/demo"),
            Some(("x/*/*/*".to_owned(), "x/demo/app/src".to_owned()))
        );
        assert_eq!(taking(workspace, "demo"), None);
    }
}
