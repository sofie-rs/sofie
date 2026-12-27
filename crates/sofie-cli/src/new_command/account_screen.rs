use std::path::PathBuf;

use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens;
use sofie_model::App;
use syn::{Item, UseTree};

use super::Edits;
use crate::gen_command::GenError;
use crate::source_edits::{add_import, read};

/// A member's own screen sofie-identity ships, mounted in one of the module's areas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountScreen {
    Sessions,
    Password,
    TwoFactor,
    Passkeys,
    Connections,
    AccountData,
}

impl AccountScreen {
    pub const ALL: [Self; 6] = [
        Self::Sessions,
        Self::Password,
        Self::TwoFactor,
        Self::Passkeys,
        Self::Connections,
        Self::AccountData,
    ];

    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|screen| screen.name() == name)
    }

    /// Its name on the command line, the sofie-identity feature that brings it, and the
    /// sofie-identity module mounting it.
    fn parts(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Sessions => ("sessions", "session-screens", "sessions"),
            Self::Password => ("password", "password-change", "password_change"),
            Self::TwoFactor => ("two-factor", "totp", "two_factor"),
            Self::Passkeys => ("passkeys", "passkeys", "passkeys"),
            Self::Connections => ("connections", "oauth", "oauth"),
            Self::AccountData => ("account-data", "account-data", "account_data"),
        }
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        self.parts().0
    }

    fn mount(self) -> String {
        format!("{IDENTITY}::{}::routes", self.parts().2)
    }
}

/// The app's `app` mounts it for the area, as `sofie routes` reads it, and the app's
/// sofie-identity dependency gets its feature.
pub(super) fn new_account_screen(
    edits: &mut Edits,
    app: &App,
    area: &str,
    screen: AccountScreen,
) -> Result<(), GenError> {
    let area = defined_area(app, area)?;
    refuse_mounted(app, &screen.mount())?;
    edits.enable_feature(&app.app, "sofie-identity", screen.parts().1)?;
    mount(edits, app, IDENTITY, &[&area], |[area]| {
        vec![format!("{}::<{area}>", screen.mount())]
    })
}

/// Signing in as a member of `member` for a permitted principal of `permitted`, each area
/// mounting its half.
pub(super) fn new_impersonation(
    edits: &mut Edits,
    app: &App,
    permitted: &str,
    member: &str,
) -> Result<(), GenError> {
    let permitted = defined_area(app, permitted)?;
    let member = defined_area(app, member)?;
    refuse_mounted(app, IMPERSONATION)?;
    edits.enable_feature(&app.app, "sofie-identity", "impersonation")?;
    mount(
        edits,
        app,
        IDENTITY,
        &[&permitted, &member],
        |[permitted, member]| {
            vec![
                format!("{IMPERSONATION}::routes::<{permitted}, {member}>"),
                format!("{IMPERSONATION}::stop_routes::<{member}, {permitted}>"),
            ]
        },
    )
}

const IDENTITY: &str = "sofie_identity";
const IMPERSONATION: &str = "sofie_identity::impersonation";

/// Organizations with their members, where `organization` acts for one and `member` holds
/// an account's list of them; both mounted, and the app depending on sofie-tenancy.
pub(super) fn new_tenancy(
    edits: &mut Edits,
    app: &App,
    organization: &str,
    member: &str,
) -> Result<(), GenError> {
    let organization = defined_area(app, organization)?;
    let member = defined_area(app, member)?;
    refuse_mounted(app, TENANCY)?;
    edits.depend_on_workspace(&app.app, "sofie-tenancy")?;
    mount(
        edits,
        app,
        TENANCY,
        &[&organization, &member],
        |[organization, member]| {
            vec![
                format!("{TENANCY}::member_routes::<{member}, {organization}>"),
                format!("{TENANCY}::organization_routes::<{organization}, {member}>"),
            ]
        },
    )
}

const TENANCY: &str = "sofie_tenancy";

fn app_library(app: &App) -> PathBuf {
    app.app.path.join("src").join("lib.rs")
}

fn refuse_mounted(app: &App, mounted: &str) -> Result<(), GenError> {
    let library = app_library(app);
    if read(&library)?.contains(mounted) {
        return Err(GenError::Usage(format!(
            "{} mounts `{mounted}` already",
            library.display()
        )));
    }
    Ok(())
}

/// `mounts` writes the routes from each area's name, chosen before any is written.
fn mount<const AREAS: usize>(
    edits: &mut Edits,
    app: &App,
    module: &str,
    areas: &[&str; AREAS],
    mounts: impl Fn([&str; AREAS]) -> Vec<String>,
) -> Result<(), GenError> {
    let library = app_library(app);
    edits.edit_rust(&library, |text| {
        library_mounting(text, module, areas, &mounts).ok_or_else(|| {
            let wanted: Vec<String> = mounts(*areas)
                .iter()
                .map(|mounted| format!("`.area(\"{module}\", {mounted})`"))
                .collect();
            GenError::Usage(format!(
                "{} does not build the app with `wiring::app(…)`; add {} where it does",
                library.display(),
                wanted.join(" and ")
            ))
        })
    })
}

fn library_mounting<const AREAS: usize>(
    text: &str,
    module: &str,
    areas: &[&str; AREAS],
    mounts: &impl Fn([&str; AREAS]) -> Vec<String>,
) -> Option<String> {
    let (imported, names) = imported_names(text, areas);
    mounts(names.each_ref().map(String::as_str))
        .iter()
        .try_fold(imported, |text, mounted| mounted_as(&text, module, mounted))
}

fn defined_area(app: &App, name: &str) -> Result<String, GenError> {
    app.areas()
        .into_iter()
        .find(|known| known.name == name && known.definition.is_some())
        .map(|known| known.type_path)
        .ok_or_else(|| GenError::Usage(format!("the app defines no area `{name}`")))
}

/// The text importing the area's type, and the name to write it by; none when that name
/// already means something else here.
fn importable<'path>(text: &str, type_path: &'path str) -> Option<(String, &'path str)> {
    let (parent, name) = type_path.rsplit_once("::")?;
    let file = syn::parse_file(text).ok()?;
    let already_imported = file
        .items
        .iter()
        .any(|item| matches!(item, Item::Use(import) if binds(&import.tree, "", name, type_path)));
    if already_imported {
        return Some((text.to_owned(), name));
    }
    if names(file.to_token_stream(), name) {
        return None;
    }
    Some((add_import(text, &format!("use {parent}"), name), name))
}

fn binds(tree: &UseTree, prefix: &str, name: &str, type_path: &str) -> bool {
    let joined = |ident: &syn::Ident| {
        if prefix.is_empty() {
            ident.to_string()
        } else {
            format!("{prefix}::{ident}")
        }
    };
    match tree {
        UseTree::Path(path) => binds(&path.tree, &joined(&path.ident), name, type_path),
        UseTree::Name(used) => used.ident == name && joined(&used.ident) == type_path,
        UseTree::Rename(rename) => rename.rename == name && joined(&rename.ident) == type_path,
        UseTree::Glob(_) => false,
        UseTree::Group(group) => group
            .items
            .iter()
            .any(|item| binds(item, prefix, name, type_path)),
    }
}

/// Each area named by its type alone where it can be imported, by its full path otherwise.
fn imported_names<const AREAS: usize>(
    text: &str,
    areas: &[&str; AREAS],
) -> (String, [String; AREAS]) {
    let mut imported = text.to_owned();
    let names = areas.map(|area| match importable(&imported, area) {
        Some((with_import, name)) => {
            imported = with_import;
            name.to_owned()
        }
        None => area.to_owned(),
    });
    (imported, names)
}

fn names(tokens: TokenStream, name: &str) -> bool {
    tokens.into_iter().any(|token| match token {
        TokenTree::Ident(ident) => ident == name,
        TokenTree::Group(group) => names(group.stream(), name),
        TokenTree::Punct(_) | TokenTree::Literal(_) => false,
    })
}

/// The wiring's app gets one `.area(…)` more, the first turning it into a chain. Its
/// arguments vary: an app with flags passes them as well.
fn mounted_as(text: &str, module: &str, mounted: &str) -> Option<String> {
    let area = format!("\n        .area(\"{module}\", {mounted})");
    let start = text.find(WIRED)?;
    let end = start + text[start..].find(')')? + 1;
    if text[end..].starts_with('?') {
        let end = end + 1;
        return Some(format!("{}{area}{}", &text[..end], &text[end..]));
    }
    Some(format!(
        "{}Ok({}?{area}){}",
        &text[..start],
        &text[start..end],
        &text[end..]
    ))
}

const WIRED: &str = "wiring::app(";

#[cfg(test)]
mod tests {
    use super::AccountScreen;

    #[test]
    fn mounts_chain_on_the_wiring_s_app() {
        let library = "pub async fn app(db: Db) -> Result<App> {\n    wiring::app(db)\n}\n";

        let once = super::mounted_as(
            library,
            "sofie_identity",
            "sofie_identity::sessions::routes::<A>",
        )
        .unwrap();
        let twice = super::mounted_as(
            &once,
            "sofie_identity",
            "sofie_identity::passkeys::routes::<A>",
        )
        .unwrap();

        assert_eq!(
            twice,
            "pub async fn app(db: Db) -> Result<App> {\n    Ok(wiring::app(db)?\n        \
             .area(\"sofie_identity\", sofie_identity::passkeys::routes::<A>)\n        \
             .area(\"sofie_identity\", sofie_identity::sessions::routes::<A>))\n}\n"
        );
    }

    #[test]
    fn mounts_chain_on_the_wiring_s_app_given_flags_as_well() {
        let library = "pub async fn app(db: Db, flags: Flags) -> Result<App> {\n    wiring::app(db, flags)\n}\n";

        let once = super::mounted_as(
            library,
            "sofie_tenancy",
            "sofie_tenancy::member_routes::<A, B>",
        )
        .unwrap();
        let twice = super::mounted_as(
            &once,
            "sofie_identity",
            "sofie_identity::passkeys::routes::<A>",
        )
        .unwrap();

        assert_eq!(
            twice,
            "pub async fn app(db: Db, flags: Flags) -> Result<App> {\n    Ok(wiring::app(db, flags)?\n        \
             .area(\"sofie_identity\", sofie_identity::passkeys::routes::<A>)\n        \
             .area(\"sofie_tenancy\", sofie_tenancy::member_routes::<A, B>))\n}\n"
        );
    }

    #[test]
    fn mounts_name_areas_by_an_imported_type() {
        let library = "use contract::area::Staff;\n\nfn app() {}\n";

        let (text, names) = super::imported_names(
            library,
            &["contract::area::Member", "contract::area::Staff"],
        );

        assert_eq!(
            text,
            "use contract::area::{Member, Staff};\n\nfn app() {}\n"
        );
        assert_eq!(names, ["Member", "Staff"]);
    }

    #[test]
    fn mounts_keep_the_full_path_of_a_name_taken_by_another_type() {
        let library = "use other::Member;\n\nfn app() {}\n";

        let (text, names) = super::imported_names(library, &["contract::area::Member"]);

        assert_eq!(text, library);
        assert_eq!(names, ["contract::area::Member"]);
    }

    #[test]
    fn an_area_path_ending_another_keeps_its_own_name() {
        let library = "pub async fn app(db: Db) -> Result<App> {\n    wiring::app(db)\n}\n";

        let mount = |areas| {
            super::library_mounting(library, "sofie_tenancy", &areas, &|[first, second]| {
                vec![format!("routes::<{first}, {second}>")]
            })
            .unwrap()
        };

        let mounted = mount(["a_contract::area::Staff", "b_a_contract::area::Staff"]);
        assert!(
            mounted.contains("routes::<Staff, b_a_contract::area::Staff>"),
            "{mounted}"
        );
        let mounted = mount(["b_a_contract::area::Staff", "a_contract::area::Staff"]);
        assert!(
            mounted.contains("routes::<Staff, a_contract::area::Staff>"),
            "{mounted}"
        );
        assert_eq!(mounted.matches("use ").count(), 1, "{mounted}");
    }

    #[test]
    fn each_name_reads_back_as_its_screen() {
        for screen in AccountScreen::ALL {
            assert_eq!(AccountScreen::parse(screen.name()), Some(screen));
        }
        assert_eq!(AccountScreen::parse("profile"), None);
    }
}
