use std::path::Path;

use sofie_model::naming::{RouteSite, handler_module};
use sofie_model::{App, Method, Modifier, Module, Then};

use super::{Finding, Rule};

pub(super) fn check_routes(app: &App) -> Vec<Finding> {
    let sites = app.route_sites();
    let mut findings = undeclared_route_files(&app.modules);
    findings.extend(unrouted_areas(&app.modules));
    for &site in &sites {
        findings.extend(misrouted_handler(site));
        findings.extend(missing_screen(site));
        findings.extend(unrouted_then_screen(site));
        findings.extend(unrouted_export(site, &sites));
    }
    findings
}

fn undeclared_route_files(modules: &[Module]) -> Vec<Finding> {
    let areas = modules.iter().flat_map(|module| &module.areas);
    let mut findings = Vec::new();
    for area in areas {
        if !area.declared {
            findings.push(undeclared(
                &area.routes_file,
                &area.area,
                "routes",
                "its routes",
            ));
        }
        if let Some(menu) = area.menu.as_ref().filter(|menu| !menu.declared) {
            findings.push(undeclared(
                &menu.file,
                &area.area,
                "menu",
                "its menu entries",
            ));
        }
    }
    findings
}

fn unrouted_areas(modules: &[Module]) -> Vec<Finding> {
    modules
        .iter()
        .flat_map(|module| &module.unrouted_areas)
        .map(|folder| {
            let area = folder
                .file_name()
                .map_or_default(|name| name.to_string_lossy().into_owned());
            Finding {
                rule: Rule::UndeclaredRoutes,
                file: folder.join("routes.rs"),
                line: 1,
                message: format!(
                    "the `{area}` area folder has no routes.rs, so the build would silently \
                     leave its screens and menu out"
                ),
                fix: format!(
                    "add routes.rs with `pub fn routes(routes: &mut Routes<Area>)` for the \
                     `{area}` area, or move what the folder holds"
                ),
            }
        })
        .collect()
}

fn undeclared(file: &Path, area: &str, module: &str, what: &str) -> Finding {
    Finding {
        rule: Rule::UndeclaredRoutes,
        file: file.to_path_buf(),
        line: 1,
        message: format!(
            "the `{area}` {module} file is not reachable through `mod` declarations, so the \
             build would silently leave {what} out"
        ),
        fix: format!(
            "write `mod areas;` in the crate root and `sofie gen` declares every area's files in \
             `areas/mod.rs`; a crate root declaring them itself needs \
             `mod areas {{ pub mod {area} {{ pub mod {module}; }} }}`"
        ),
    }
}

fn misrouted_handler(site: RouteSite<'_>) -> Option<Finding> {
    let expected_root = handler_module(site.route.method);
    let handler = site.route.handler.join("::");
    if site.route.is_built_in()
        || site.route.handler.first().map(String::as_str) == Some(expected_root)
        || (site.route.method != Method::Get
            && site.module.code.is_move_action(&site.route.handler))
    {
        return None;
    }
    // A bare name the model could not resolve, such as one behind two globs, has no known
    // module, so it could be a writing action under GET.
    if site.route.handler.len() == 1 {
        return Some(Finding {
            rule: Rule::RouteKind,
            file: site.area.routes_file.clone(),
            line: site.route.line,
            message: format!(
                "{} {} is handled by `{handler}`, which cannot be traced to `queries` or \
                 `actions`, so whether a GET changes state cannot be checked",
                site.route.method.name(),
                site.route.path
            ),
            fix: format!(
                "name it by its module, as `{expected_root}::{handler}`, or import it by name \
                 instead of through a glob"
            ),
        });
    }
    Some(Finding {
        rule: Rule::RouteKind,
        file: site.area.routes_file.clone(),
        line: site.route.line,
        message: format!(
            "{} {} is handled by `{handler}`, which is not under `{expected_root}`: a GET must \
             never change state and an action must never be a GET",
            site.route.method.name(),
            site.route.path
        ),
        fix: format!(
            "route a query under GET and an action under POST, PUT, PATCH or DELETE, so this \
             handler belongs in `{expected_root}`"
        ),
    })
}

fn missing_screen(site: RouteSite<'_>) -> Option<Finding> {
    let name = site
        .route
        .screen
        .as_deref()
        .filter(|_| !site.route.is_resource())?;
    let template = site.area.screen_file(name);
    if site.area.screens.contains(&template) {
        return None;
    }
    Some(Finding {
        rule: Rule::MissingScreen,
        file: site.area.routes_file.clone(),
        line: site.route.line,
        message: format!(
            "{} renders screen `{name}`, but {} does not exist, so the app would refuse to serve",
            site.route.path,
            template.display()
        ),
        fix: format!("create {} or name an existing screen", template.display()),
    })
}

fn unrouted_then_screen(site: RouteSite<'_>) -> Option<Finding> {
    let Some(Then::Screen { screen: name, .. }) = &site.route.then else {
        return None;
    };
    let rendering = site
        .area
        .routes
        .iter()
        .filter(|route| route.screen.as_ref() == Some(name))
        .count();
    let problem = match rendering {
        1 => return None,
        0 => "no `.screen(…)` route in this area renders it".to_owned(),
        _ => format!("{rendering} `.screen(…)` routes render it, so its loader is ambiguous"),
    };
    Some(Finding {
        rule: Rule::ThenScreen,
        file: site.area.routes_file.clone(),
        line: site.route.line,
        message: format!(
            "{} {} refreshes screen `{name}`, but {problem}; the app would refuse to serve",
            site.route.method.name(),
            site.route.path
        ),
        fix: format!("route screen `{name}` exactly once in this file, or refresh another screen"),
    })
}

/// Another module may route the export into the same area.
fn unrouted_export(site: RouteSite<'_>, sites: &[RouteSite<'_>]) -> Option<Finding> {
    let export = site
        .route
        .modifiers
        .iter()
        .find_map(|modifier| match modifier {
            Modifier::Exports(path) => Some(path),
            _ => None,
        })?;
    let exporting = sites
        .iter()
        .filter(|other| other.area.area == site.area.area && other.route.method == Method::Get)
        .find(|other| other.route.path == *export);
    let csv = |route: &sofie_model::Route| {
        route
            .modifiers
            .iter()
            .any(|modifier| matches!(modifier, Modifier::Document(media) if media.ends_with("Csv")))
    };
    let problem = match exporting {
        Some(other) if csv(other.route) => return None,
        Some(_) => "which does not answer `.document(Media::Csv)`",
        None => "but no GET route of this area is at that path",
    };
    Some(Finding {
        rule: Rule::ExportRoute,
        file: site.area.routes_file.clone(),
        line: site.route.line,
        message: format!(
            "GET {} exports to {export}, {problem}; the app would refuse to serve",
            site.route.path
        ),
        fix: format!(
            "route `routes.get(\"{export}\", …).document(Media::Csv)` in this area, or export to \
             the path of one"
        ),
    })
}
