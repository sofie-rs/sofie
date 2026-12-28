//! Only fixes that have exactly one form; nothing that needs a decision.

use std::path::{Path, PathBuf};

use sofie_check::{AllowList, Finding, Rule, missing_gen_exports};
use sofie_model::naming::relative_path;
use sofie_model::{App, Crate, Module};

use crate::check_command::check_app;
use crate::gen_command::{GenError, io_error, read_existing, regenerate};
use crate::new_command::edits::with_feature_on;
use crate::new_command::task::tasks_wiring;
use crate::rustfmt::format_rust;
use crate::source_edits::{
    add_dependency, append_lines, declare_module, read, with_dependency_line, write,
};
use crate::wiring::{crossing_traits, entry_point_edits, exposed_aggregates, render_area_modules};

pub struct FixReport {
    pub applied: Vec<String>,
    pub remaining: Vec<Finding>,
}

pub fn fix_app(root: &Path) -> Result<FixReport, GenError> {
    let app = sofie_model::load(root).map_err(GenError::Model)?;
    let mut applied = Vec::new();
    for module in &app.modules {
        applied.extend(declare_missing_modules(&app, module)?);
    }
    applied.extend(
        wire_generated_code(&app)?
            .into_iter()
            .map(|(_, change)| change),
    );
    applied.extend(add_app_dependencies(&app)?);
    let mut remaining = check_app(root)?;
    let only_stale = remaining.iter().all(|finding| is_stale(finding.rule));
    if !remaining.is_empty() && only_stale {
        applied.extend(regenerate(root)?);
        remaining = check_app(root)?;
    }
    // The dead code check runs only once the generated files are current.
    let removed = remove_stale_allowances(&app, &remaining)?;
    if !removed.is_empty() {
        applied.extend(removed);
        remaining = check_app(root)?;
    }
    Ok(FixReport { applied, remaining })
}

/// An allowance whose item is used or gone has nothing left to allow.
fn remove_stale_allowances(app: &App, findings: &[Finding]) -> Result<Vec<String>, GenError> {
    let mut files: Vec<(&Path, Vec<usize>)> = Vec::new();
    for finding in findings
        .iter()
        .filter(|finding| finding.rule == Rule::StaleAllowance)
    {
        match files.iter_mut().find(|(file, _)| *file == finding.file) {
            Some((_, lines)) => lines.push(finding.line),
            None => files.push((&finding.file, vec![finding.line])),
        }
    }
    let mut removed = Vec::new();
    for (file, lines) in files {
        let left = AllowList::without_entries(&read(file)?, &lines);
        if left.trim().is_empty() {
            std::fs::remove_file(file).map_err(|source| io_error(file, source))?;
        } else {
            write(file, left)?;
        }
        removed.push(format!(
            "removed {} stale allowance(s) from {}",
            lines.len(),
            shown(app, file)
        ));
    }
    Ok(removed)
}

fn is_stale(rule: Rule) -> bool {
    matches!(rule, Rule::StaleWiring | Rule::StaleDocs)
}

fn declare_missing_modules(app: &App, module: &Module) -> Result<Vec<String>, GenError> {
    let mut paths: Vec<Vec<&str>> = Vec::new();
    if module
        .manifest
        .as_ref()
        .is_some_and(|manifest| !manifest.declared)
    {
        paths.push(vec!["module"]);
    }
    if module
        .config
        .as_ref()
        .is_some_and(|config| !config.declared)
    {
        paths.push(vec!["config"]);
    }
    for area in &module.areas {
        if !area.declared {
            paths.push(vec!["areas", &area.area, "routes"]);
        }
        if area.menu.as_ref().is_some_and(|menu| !menu.declared) {
            paths.push(vec!["areas", &area.area, "menu"]);
        }
    }
    let root = module.krate.path.join("src").join("lib.rs");
    let mut applied = Vec::new();
    for path in paths {
        if let Some(file) = declare_module(&root, &path)? {
            applied.push(format!(
                "declared `{}` in {}",
                path.join("::"),
                shown(app, &file)
            ));
        }
    }
    Ok(applied)
}

/// What makes the generated code reachable, in its one form: a contract declaring and
/// exporting its `gen` module, `lib.rs` and `main` passing the flags the wiring takes, and
/// `main` handing the wiring's tasks to the runner. `sofie gen` writes it too, so an app a
/// generator or a hand edit leaves builds.
pub(crate) fn wire_generated_code(app: &App) -> Result<Vec<(PathBuf, String)>, GenError> {
    let mut applied = Vec::new();
    for module in &app.modules {
        applied.extend(export_generated(app, module)?);
        applied.extend(declare_areas(app, module)?);
    }
    for module in &app.modules {
        // The derive writes an aggregate's default factory only with `factories` on in the
        // crate's own build, which an app's features reach only when the app is built too.
        let features = [
            (!module.tasks.is_empty()).then_some("tasks"),
            module.config.is_some().then_some("config"),
            (!module.code.aggregates.is_empty()).then_some("factories"),
        ];
        for feature in features.into_iter().flatten() {
            let manifest = module.krate.path.join("Cargo.toml");
            let text = read(&manifest)?;
            // A dependency written over several lines is left to the build's own error.
            if let Some(edited) = with_feature_on(&text, "sofie", feature)
                && edited != text
            {
                write(&manifest, &edited)?;
                let change = format!("turned sofie's `{feature}` on in {}", shown(app, &manifest));
                applied.push((manifest, change));
            }
        }
    }
    // Before the tasks, whose runner keeps the flags this picks.
    for edit in entry_point_edits(app)? {
        write(&edit.file, &edit.text)?;
        let change = format!(
            "called `{}` in place of `{}` in {}",
            edit.expected,
            edit.found,
            shown(app, &edit.file)
        );
        applied.push((edit.file, change));
    }
    let declares_tasks = app.modules.iter().any(|module| !module.tasks.is_empty());
    // A `main` it cannot change is left to `sofie check`'s `task-runner` finding.
    if declares_tasks && let Ok(files) = tasks_wiring(app)? {
        for (file, text) in files {
            write(&file, format_rust(&text, &file).map_err(GenError::Rustfmt)?)?;
            let change = format!(
                "handed the wiring's tasks to the runner in {}",
                shown(app, &file)
            );
            applied.push((file, change));
        }
    }
    Ok(applied)
}

/// Before anything is rendered: the model reads only the files `mod` declarations reach.
fn declare_areas(app: &App, module: &Module) -> Result<Option<(PathBuf, String)>, GenError> {
    let Some((file, text)) = render_area_modules(module) else {
        return Ok(None);
    };
    let text = format_rust(&text, &file).map_err(GenError::Rustfmt)?;
    if read_existing(&file)?.as_deref() == Some(text.as_str()) {
        return Ok(None);
    }
    write(&file, text)?;
    let change = format!("declared the area files in {}", shown(app, &file));
    Ok(Some((file, change)))
}

fn export_generated(app: &App, module: &Module) -> Result<Vec<(PathBuf, String)>, GenError> {
    let Some(contract) = &module.contract else {
        return Ok(Vec::new());
    };
    let lines = generated_export_lines(app, module);
    let mut applied = Vec::new();
    if !lines.is_empty() {
        let root = contract.path.join("src").join("lib.rs");
        append_lines(&root, &lines)?;
        let change = format!("added `{}` to {}", lines.join(" "), shown(app, &root));
        applied.push((root, change));
    }
    let exports_gen = module.contract_declares_gen || !lines.is_empty();
    let names_framework = contract
        .dependencies
        .iter()
        .any(|dependency| dependency.crate_name == "sofie");
    // The generated code names `sofie`, which a contract fresh from `sofie new module` lacks.
    if exports_gen && !names_framework {
        let manifest = contract.path.join("Cargo.toml");
        write(
            &manifest,
            with_dependency_line(&read(&manifest)?, "sofie.workspace = true\n"),
        )?;
        let change = format!("added `sofie` to {}", shown(app, &manifest));
        applied.push((manifest, change));
    }
    Ok(applied)
}

/// What the contract's `lib.rs` lacks to declare and export the code `sofie gen` writes into it.
pub(crate) fn generated_export_lines(app: &App, module: &Module) -> Vec<String> {
    let missing = missing_gen_exports(app, module);
    let needs_gen = !missing.is_empty()
        || module
            .defined_areas
            .iter()
            .any(sofie_model::AreaDefinition::needs_generated_member_area);
    let mut lines = Vec::new();
    if needs_gen && !module.contract_declares_gen {
        lines.push("mod r#gen;".to_owned());
    }
    lines.extend(missing.iter().map(|name| format!("pub use r#gen::{name};")));
    lines
}

fn add_app_dependencies(app: &App) -> Result<Vec<String>, GenError> {
    let manifest = app.app.path.join("Cargo.toml");
    let mut applied = Vec::new();
    for (package, path) in wired_crates(app) {
        if app.depends_on(package) {
            continue;
        }
        let Some(relative) = relative_path(&app.app.path, path) else {
            continue;
        };
        add_dependency(&manifest, package, &relative)?;
        applied.push(format!(
            "added `{package}` to the [dependencies] of {}",
            shown(app, &manifest)
        ));
    }
    Ok(applied)
}

/// Every crate the generated app wiring names by path.
fn wired_crates(app: &App) -> Vec<(&str, &Path)> {
    let mut needed: Vec<&Crate> = Vec::new();
    for module in &app.modules {
        needed.push(&module.krate);
        if let Some(contract) = module
            .contract
            .as_ref()
            .filter(|_| wiring_names_contract(app, module))
        {
            needed.push(contract);
        }
        needed.extend(module.extensions.iter().filter_map(|extension| {
            let first = extension.contract.first()?;
            app.modules
                .iter()
                .filter_map(|other| other.contract.as_ref())
                .find(|contract| &contract.crate_name == first)
        }));
    }
    needed.extend(app.split.remote.iter().map(|remote| &remote.contract));
    let mut needed: Vec<(&str, &Path)> = needed
        .into_iter()
        .map(|krate| (krate.package.as_str(), krate.path.as_path()))
        .collect();
    needed.sort_unstable();
    needed.dedup();
    needed
}

fn wiring_names_contract(app: &App, module: &Module) -> bool {
    let signs_members_in = app.identity.is_some() && !module.defined_areas.is_empty();
    let mounts_routes = module
        .defined_areas
        .iter()
        .any(|area| !area.mounts.is_empty());
    let serves_traits = app.split.serves.contains(&module.krate.crate_name)
        && crossing_traits(&module.contract_traits).next().is_some();
    signs_members_in
        || mounts_routes
        || serves_traits
        || !module.implementations.is_empty()
        || exposed_aggregates(module).next().is_some()
}

fn shown(app: &App, file: &Path) -> String {
    file.strip_prefix(&app.root)
        .unwrap_or(file)
        .display()
        .to_string()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use sofie_check::{Finding, Rule};
    use sofie_model::Provision;
    use sofie_model::testing::{TemporaryDirectory, app, krate, module};

    use super::{remove_stale_allowances, wired_crates};

    fn provision(contract: &str) -> Provision {
        Provision {
            contract: contract.split("::").map(str::to_owned).collect(),
            ty: vec!["Impl".to_owned()],
            unit: true,
            file: PathBuf::from("src/lib.rs"),
            line: 1,
        }
    }

    #[test]
    fn the_app_depends_on_each_contract_its_wiring_provides_or_extends() {
        let mut payments = module("shop-payments", "modules/payments");
        payments.contract = Some(krate("payments-contract", "modules/payments/contract"));
        payments.implementations = vec![provision("payments_contract::Payments")];
        let mut orders = module("shop-orders", "modules/orders");
        orders.extensions = vec![provision("payments_contract::Refunds")];
        let mut idle = module("shop-idle", "modules/idle");
        idle.contract = Some(krate("idle-contract", "modules/idle/contract"));

        let app = app("/shop", vec![payments, orders, idle]);
        let packages: Vec<&str> = wired_crates(&app)
            .into_iter()
            .map(|(package, _)| package)
            .collect();

        assert_eq!(
            packages,
            [
                "payments-contract",
                "shop-idle",
                "shop-orders",
                "shop-payments"
            ]
        );
    }

    fn stale(file: std::path::PathBuf, line: usize) -> Finding {
        Finding {
            rule: Rule::StaleAllowance,
            file,
            line,
            message: String::new(),
            fix: String::new(),
        }
    }

    #[test]
    fn removes_each_stale_allowance_from_its_own_file() {
        let directory = TemporaryDirectory::new("sofie-fix-stale");
        let entries = "[[item]]\nname = \"a\"\n\n[[item]]\nname = \"b\"\n";
        let items = directory.write("dead-code-allow.toml", entries);
        let locks = directory.write("lock-allow.toml", entries);
        let findings = [stale(items.clone(), 1), stale(locks.clone(), 4)];

        let removed =
            remove_stale_allowances(&app(directory.root(), Vec::new()), &findings).unwrap();

        assert_eq!(removed.len(), 2);
        assert_eq!(
            std::fs::read_to_string(items).unwrap(),
            "[[item]]\nname = \"b\"\n"
        );
        assert_eq!(
            std::fs::read_to_string(locks).unwrap(),
            "[[item]]\nname = \"a\"\n"
        );
    }
}
