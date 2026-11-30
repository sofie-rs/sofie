//! The app's own `lib.rs`, `main.rs` and binaries under `src/bin` start the generated wiring,
//! whose `app` and `worker` take the app's flags once a module declares one.

use std::ops::Range;
use std::path::{Path, PathBuf};

use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens;
use sofie_model::App;
use syn::spanned::Spanned;
use syn::{File, Item, ItemUse, UseGroup, UsePath, UseTree, Visibility};

use crate::gen_command::GenError;
use crate::rustfmt::format_rust;
use crate::source_edits::{files_with_extension, read};

const FLAGS: &str = "Flags";
const WIRED_APP: &str = "wiring::app(";
const FLAGGED_ARGUMENT: &str = "flags";

/// Each pair starts the same app, without and with flags.
const RUNNERS: [(&str, &str); 3] = [
    ("run", "run_with_flags"),
    ("run_with_tasks", "run_with_flags_and_tasks"),
    ("run_worker", "run_worker_with_flags"),
];

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct EntryPointEdit {
    pub(crate) file: PathBuf,
    pub(crate) line: usize,
    pub(crate) found: String,
    pub(crate) expected: String,
    pub(crate) text: String,
}

pub(crate) fn entry_point_edits(app: &App) -> Result<Vec<EntryPointEdit>, GenError> {
    let flags = app.has_feature_flags();
    let source = app.app.path.join("src");
    let mut edits = Vec::new();
    let library = source.join("lib.rs");
    if library.is_file() {
        edits.extend(library_edit(&read(&library)?, flags, &library)?);
    }
    let mut runners = vec![source.join("main.rs")];
    runners.extend(files_with_extension(&source.join("bin"), "rs")?);
    for runner in runners.iter().filter(|runner| runner.is_file()) {
        edits.extend(runner_edit(&read(runner)?, flags, runner));
    }
    Ok(edits)
}

/// Only a call and a signature agreeing with each other are changed; anything else is the
/// author's own and left to the build.
fn library_edit(text: &str, flags: bool, file: &Path) -> Result<Option<EntryPointEdit>, GenError> {
    let Some(call) = Parenthesized::find(text, WIRED_APP) else {
        return Ok(None);
    };
    let Some(signature) = Parenthesized::find(text, "fn app(") else {
        return Ok(None);
    };
    let present = call.items.len();
    if present == usize::from(flags) + 1
        || present != signature.items.len()
        || !(1..=2).contains(&present)
    {
        return Ok(None);
    }
    let flags_parameter = format!("{FLAGGED_ARGUMENT}: {FLAGS}");
    let (arguments, parameters) = if flags {
        (
            vec![call.items[0], FLAGGED_ARGUMENT],
            vec![signature.items[0], flags_parameter.as_str()],
        )
    } else {
        (vec![call.items[0]], vec![signature.items[0]])
    };
    let line = line_of(text, call.span.start);
    let found = format!("{WIRED_APP}{})", call.items.join(", "));
    let expected = format!("{WIRED_APP}{})", arguments.join(", "));
    let mut replacements = [
        (call.span, expected.clone()),
        (signature.span, format!("fn app({})", parameters.join(", "))),
    ];
    // The later span first, so the earlier one's offsets still hold.
    replacements.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
    let mut edited = text.to_owned();
    for (span, replacement) in replacements {
        edited.replace_range(span, &replacement);
    }
    let Some(edited) = with_flags_import_matching(&edited, flags) else {
        return Ok(None);
    };
    Ok(Some(EntryPointEdit {
        file: file.to_path_buf(),
        line,
        found,
        expected,
        text: format_rust(&edited, file).map_err(GenError::Rustfmt)?,
    }))
}

fn runner_edit(text: &str, flags: bool, file: &Path) -> Option<EntryPointEdit> {
    for (flagless, flagged) in RUNNERS {
        let (from, to) = if flags {
            (flagless, flagged)
        } else {
            (flagged, flagless)
        };
        let found = format!("sofie::{from}");
        let Some(start) = text.find(&format!("{found}(")) else {
            continue;
        };
        let expected = format!("sofie::{to}");
        let mut edited = text.to_owned();
        edited.replace_range(start..start + found.len(), &expected);
        return Some(EntryPointEdit {
            file: file.to_path_buf(),
            line: line_of(text, start),
            text: edited,
            found,
            expected,
        });
    }
    None
}

/// A call or signature: its span through the closing parenthesis and its comma separated items.
struct Parenthesized<'text> {
    span: Range<usize>,
    items: Vec<&'text str>,
}

impl<'text> Parenthesized<'text> {
    fn find(text: &'text str, opening: &str) -> Option<Self> {
        let start = text.find(opening)?;
        let list_start = start + opening.len();
        let list_end = list_start + text[list_start..].find(')')?;
        let list = &text[list_start..list_end];
        if list.contains('(') {
            return None;
        }
        let items = list
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .collect();
        Some(Self {
            span: start..list_end + 1,
            items,
        })
    }
}

/// Imports `Flags` unless it is in scope; drops the import once nothing else names it.
fn with_flags_import_matching(text: &str, flags: bool) -> Option<String> {
    let file = syn::parse_file(text).ok()?;
    let imports: Vec<&ItemUse> = file
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Use(import) => Some(import),
            _ => None,
        })
        .collect();
    let imported = imports
        .iter()
        .any(|import| brings_flags(&import.tree, None));
    if flags {
        return Some(if imported {
            text.to_owned()
        } else {
            with_flags_import(text, &file)
        });
    }
    // A re-export is the app's own API, so it keeps the import too.
    let named_by_imports: usize = imports
        .iter()
        .filter(|import| matches!(import.vis, Visibility::Inherited))
        .map(|import| flags_named_in(import.to_token_stream()))
        .sum();
    let named = flags_named_in(file.to_token_stream());
    if named > named_by_imports {
        return Some(text.to_owned());
    }
    Some(without_flags_imports(text, &imports))
}

/// Beside the first plain import, where rustfmt sorts it into the group; never under another
/// item's attributes or above the file's inner doc comments.
fn with_flags_import(text: &str, file: &File) -> String {
    let plain_import = file.items.iter().find(|item| {
        matches!(item, Item::Use(import) if import.attrs.is_empty() && matches!(import.vis, Visibility::Inherited))
    });
    let at = plain_import
        .or(file.items.first())
        .map_or(text.len(), |item| item.span().byte_range().start);
    format!("{}use sofie::flags::{FLAGS};\n{}", &text[..at], &text[at..])
}

fn brings_flags(tree: &UseTree, parent: Option<&syn::Ident>) -> bool {
    match tree {
        UseTree::Path(path) => brings_flags(&path.tree, Some(&path.ident)),
        UseTree::Name(name) => name.ident == FLAGS,
        UseTree::Rename(rename) => rename.rename == FLAGS,
        UseTree::Glob(_) => parent.is_some_and(|parent| parent == "flags"),
        UseTree::Group(group) => group.items.iter().any(|item| brings_flags(item, parent)),
    }
}

/// Macro bodies count too, as they are tokens a parsed tree never visits.
fn flags_named_in(tokens: TokenStream) -> usize {
    tokens
        .into_iter()
        .map(|token| match token {
            TokenTree::Ident(ident) => usize::from(ident == FLAGS),
            TokenTree::Group(group) => flags_named_in(group.stream()),
            TokenTree::Punct(_) | TokenTree::Literal(_) => 0,
        })
        .sum()
}

fn without_flags_imports(text: &str, imports: &[&ItemUse]) -> String {
    let mut edited = text.to_owned();
    // The later item first, so the earlier ones' offsets still hold.
    for import in imports.iter().rev() {
        if !brings_flags(&import.tree, None) {
            continue;
        }
        let mut range = import.span().byte_range();
        let replacement = match without_flags(&import.tree) {
            Some(tree) => ItemUse {
                tree,
                ..(*import).clone()
            }
            .to_token_stream()
            .to_string(),
            None if edited[range.end..].starts_with('\n') => {
                range.end += 1;
                String::new()
            }
            None => String::new(),
        };
        edited.replace_range(range, &replacement);
    }
    edited
}

/// `None` once nothing is left to import.
fn without_flags(tree: &UseTree) -> Option<UseTree> {
    match tree {
        UseTree::Path(path) => Some(UseTree::Path(UsePath {
            tree: Box::new(without_flags(&path.tree)?),
            ..path.clone()
        })),
        UseTree::Name(name) if name.ident == FLAGS => None,
        UseTree::Rename(rename) if rename.rename == FLAGS => None,
        UseTree::Group(group) => {
            let mut items: Vec<UseTree> = group.items.iter().filter_map(without_flags).collect();
            match items.len() {
                0 => None,
                1 => items.pop(),
                _ => Some(UseTree::Group(UseGroup {
                    items: items.into_iter().collect(),
                    ..group.clone()
                })),
            }
        }
        UseTree::Name(_) | UseTree::Rename(_) | UseTree::Glob(_) => Some(tree.clone()),
    }
}

fn line_of(text: &str, offset: usize) -> usize {
    text[..offset].matches('\n').count() + 1
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{library_edit, runner_edit};

    const FLAGLESS_LIBRARY: &str = "use sofie::db::Db;\nuse sofie::prelude::*;\n\nmod wiring;\n\n\
         pub use wiring::{MODULES, worker};\n\npub async fn app(db: Db) -> Result<App> {\n    \
         wiring::app(db)\n}\n";
    const FLAGGED_LIBRARY: &str = "use sofie::db::Db;\nuse sofie::flags::Flags;\nuse sofie::prelude::*;\n\n\
         mod wiring;\n\npub use wiring::{MODULES, worker};\n\npub async fn app(db: Db, flags: Flags) -> \
         Result<App> {\n    wiring::app(db, flags)\n}\n";

    fn library(text: &str, flags: bool) -> Option<(usize, String, String, String)> {
        library_edit(text, flags, Path::new("app/src/lib.rs"))
            .unwrap()
            .map(|edit| (edit.line, edit.found, edit.expected, edit.text))
    }

    fn main(text: &str, flags: bool) -> Option<(String, String, String)> {
        runner_edit(text, flags, Path::new("app/src/main.rs"))
            .map(|edit| (edit.found, edit.expected, edit.text))
    }

    #[test]
    fn hands_the_flags_to_the_wired_app_once_a_module_declares_one() {
        let (line, found, expected, text) = library(FLAGLESS_LIBRARY, true).unwrap();

        assert_eq!(
            (line, found.as_str(), expected.as_str()),
            (9, "wiring::app(db)", "wiring::app(db, flags)")
        );
        assert_eq!(text, FLAGGED_LIBRARY);
    }

    #[test]
    fn stops_handing_the_flags_once_no_module_declares_one() {
        let (_, found, expected, text) = library(FLAGGED_LIBRARY, false).unwrap();

        assert_eq!(
            (found.as_str(), expected.as_str()),
            ("wiring::app(db, flags)", "wiring::app(db)")
        );
        assert_eq!(text, FLAGLESS_LIBRARY);
    }

    #[test]
    fn keeps_an_app_whose_wired_call_matches_and_one_it_cannot_read() {
        assert_eq!(library(FLAGLESS_LIBRARY, false), None);
        assert_eq!(library(FLAGGED_LIBRARY, true), None);
        let disagreeing = FLAGLESS_LIBRARY.replace("app(db: Db)", "app(db: Db, extra: u8)");
        assert_eq!(library(&disagreeing, true), None);
    }

    #[test]
    fn imports_the_flags_only_where_they_are_not_in_scope() {
        let merged = FLAGLESS_LIBRARY.replace(
            "use sofie::prelude::*;",
            "use sofie::{flags::Flags, prelude::*};",
        );
        let text = library(&merged, true).unwrap().3;
        assert_eq!(
            text.matches("Flags;").count() + text.matches("Flags,").count(),
            1,
            "{text}"
        );

        let documented = format!(
            "//! The shop.\n\n#[cfg(test)]\nmod tests;\n#[cfg(test)]\nuse std::fmt;\n{FLAGLESS_LIBRARY}"
        );
        let text = library(&documented, true).unwrap().3;
        assert!(text.starts_with("//! The shop.\n"), "{text}");
        assert!(
            text.contains(
                "use sofie::flags::Flags;\nuse sofie::prelude::*;\n#[cfg(test)]\nuse std::fmt;\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn drops_the_flags_import_once_nothing_names_them() {
        let merged = FLAGGED_LIBRARY.replace(
            "use sofie::db::Db;\nuse sofie::flags::Flags;\n",
            "use sofie::{db::Db, flags::Flags};\n",
        );
        let text = library(&merged, false).unwrap().3;
        assert!(!text.contains("Flags"), "{text}");
        assert!(text.contains("use sofie::db::Db;\n"), "{text}");

        let still_named = format!("{FLAGGED_LIBRARY}\npub fn defaults(flags: &Flags) {{}}\n");
        let text = library(&still_named, false).unwrap().3;
        assert!(text.contains("use sofie::flags::Flags;\n"), "{text}");
    }

    #[test]
    fn rewrites_a_chained_wired_call_spread_over_lines() {
        let chained = FLAGGED_LIBRARY.replace(
            "    wiring::app(db, flags)\n",
            "    Ok(wiring::app(\n        db,\n        flags,\n    )?\n    .area(\"x\", x::routes))\n",
        );

        let (_, _, _, text) = library(&chained, false).unwrap();

        assert!(
            text.contains("Ok(wiring::app(db)?.area(\"x\", x::routes))"),
            "{text}"
        );
        assert!(!text.contains("Flags"), "{text}");
    }

    #[test]
    fn starts_the_app_through_the_runner_matching_its_flags() {
        let plain = "fn main() -> sofie::core::Result<()> {\n    sofie::run(shop::MODULES, shop::app, shop::worker)\n}\n";
        let flagged = plain.replace("sofie::run(", "sofie::run_with_flags(");

        let (found, expected, text) = main(plain, true).unwrap();
        assert_eq!(
            (found.as_str(), expected.as_str(), text.as_str()),
            ("sofie::run", "sofie::run_with_flags", flagged.as_str())
        );
        assert_eq!(main(&flagged, false).unwrap().2, plain);
        assert_eq!(main(plain, false), None);
        assert_eq!(main(&flagged, true), None);
    }

    #[test]
    fn keeps_the_tasks_when_switching_the_runner() {
        let tasks = "fn main() -> sofie::core::Result<()> {\n    sofie::run_with_tasks(a::MODULES, a::app, a::worker, a::tasks)\n}\n";

        let (_, expected, text) = main(tasks, true).unwrap();

        assert_eq!(expected, "sofie::run_with_flags_and_tasks");
        assert!(
            text.contains("sofie::run_with_flags_and_tasks(a::MODULES"),
            "{text}"
        );
    }
}
