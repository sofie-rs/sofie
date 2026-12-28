use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use syn::ext::IdentExt;
use syn::{Ident, Item};

use crate::load::{files_with_extension, subdirectories};
use crate::naming::{GENERATED_HEADER, file_stem};
use crate::sources::path_attribute;
use crate::{ModelError, syntax};

const AREAS: &str = "areas";
const MODULE_FILE: &str = "mod.rs";

/// What `src/areas/mod.rs` declares when `sofie gen` writes it: every Rust file under
/// `src/areas/`, as the crate root's `mod areas;` asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AreaModules {
    pub file: PathBuf,
    pub folders: Vec<AreaFolder>,
    /// Modules beside the area folders, or folders declaring their own files.
    pub modules: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AreaFolder {
    pub name: String,
    pub modules: Vec<String>,
}

impl AreaModules {
    /// `file` is `src/areas/<area>/<name>.rs`.
    pub(crate) fn declares(&self, file: &Path) -> bool {
        let folder = file.parent().map(file_stem);
        self.folders.iter().any(|declared| {
            Some(&declared.name) == folder.as_ref() && declared.modules.contains(&file_stem(file))
        })
    }
}

/// None when the crate root writes the declarations itself, inline or in a file of its own.
pub(crate) fn read_area_modules(
    crate_dir: &Path,
    parsed: &BTreeMap<PathBuf, syn::File>,
) -> Result<Option<AreaModules>, ModelError> {
    let source = crate_dir.join("src");
    let Some(root) = parsed.get(&source.join("lib.rs")) else {
        return Ok(None);
    };
    if !leaves_areas_to_gen(root, &source)? {
        return Ok(None);
    }
    let directory = source.join(AREAS);
    let mut modules: BTreeSet<String> = module_names(&directory)?.into_iter().collect();
    let mut folders = Vec::new();
    for folder in subdirectories(&directory)? {
        let Some(name) = identifier(&folder) else {
            continue;
        };
        if modules.contains(&name) {
            continue;
        }
        if folder.join(MODULE_FILE).is_file() {
            modules.insert(name);
            continue;
        }
        let mut inner = module_names(&folder)?;
        for nested in subdirectories(&folder)? {
            if nested.join(MODULE_FILE).is_file() {
                inner.extend(identifier(&nested));
            }
        }
        inner.sort();
        if !inner.is_empty() {
            folders.push(AreaFolder {
                name,
                modules: inner,
            });
        }
    }
    Ok(Some(AreaModules {
        file: directory.join(MODULE_FILE),
        folders,
        modules: modules.into_iter().collect(),
    }))
}

/// `mod areas;` with no file yet, or with the one `sofie gen` wrote.
fn leaves_areas_to_gen(root: &syn::File, source: &Path) -> Result<bool, ModelError> {
    let declared = root.items.iter().find_map(|item| match item {
        Item::Mod(module) if module.ident.unraw() == AREAS => Some(module),
        _ => None,
    });
    let Some(module) = declared.filter(|module| module.content.is_none()) else {
        return Ok(false);
    };
    if path_attribute(&source.join("lib.rs"), &module.attrs)?.is_some()
        || source.join(AREAS).with_extension("rs").is_file()
    {
        return Ok(false);
    }
    let file = source.join(AREAS).join(MODULE_FILE);
    if !file.is_file() {
        return Ok(true);
    }
    Ok(syntax::read_text(&file)?.starts_with(GENERATED_HEADER))
}

/// Whether the crate whose root is `library` leaves its area declarations to `sofie gen`.
pub fn generates_area_modules(library: &Path) -> Result<bool, ModelError> {
    let source = library.parent().unwrap_or(Path::new(""));
    leaves_areas_to_gen(&syntax::read_file(library)?, source)
}

fn module_names(directory: &Path) -> Result<Vec<String>, ModelError> {
    Ok(files_with_extension(directory, "rs")?
        .iter()
        .filter(|file| !file.ends_with(MODULE_FILE))
        .filter_map(|file| identifier(file))
        .collect())
}

/// None for a name no `mod` can carry; an area folder's is refused where its routes are read.
fn identifier(path: &Path) -> Option<String> {
    let name = file_stem(path);
    syn::parse_str::<Ident>(&name).is_ok().then_some(name)
}

#[cfg(test)]
mod tests {
    use super::{AreaFolder, AreaModules, read_area_modules};
    use crate::syntax::read_file;
    use crate::testing::TemporaryDirectory;

    fn read(directory: &TemporaryDirectory, library: &str) -> Option<AreaModules> {
        let root = directory.write("src/lib.rs", library);
        let parsed = [(root.clone(), read_file(&root).unwrap())].into();
        read_area_modules(directory.root(), &parsed).unwrap()
    }

    #[test]
    fn declares_every_rust_file_under_the_areas() {
        let directory = TemporaryDirectory::new("sofie-model-area-modules");
        for file in [
            "src/areas/web/routes.rs",
            "src/areas/web/tests.rs",
            "src/areas/web/parts/mod.rs",
            "src/areas/staff/mod.rs",
            "src/areas/staff/routes.rs",
            "src/areas/board/islands/chart.svelte",
            "src/areas/shared.rs",
        ] {
            directory.write(file, "");
        }

        let modules = read(&directory, "mod areas;\n").unwrap();

        assert_eq!(modules.modules, ["shared", "staff"]);
        assert_eq!(
            modules.folders,
            [AreaFolder {
                name: "web".to_owned(),
                modules: ["parts", "routes", "tests"].map(str::to_owned).to_vec(),
            }]
        );
        assert!(modules.declares(&directory.path("src/areas/web/routes.rs")));
        assert!(!modules.declares(&directory.path("src/areas/staff/routes.rs")));
    }

    #[test]
    fn leaves_declarations_written_by_hand_alone() {
        let directory = TemporaryDirectory::new("sofie-model-area-modules-own");
        directory.write("src/areas/web/routes.rs", "");

        assert_eq!(read(&directory, "mod module;\n"), None);
        assert_eq!(
            read(
                &directory,
                "mod areas { pub mod web { pub mod routes; } }\n"
            ),
            None
        );
        directory.write("src/areas/mod.rs", "pub mod web;\n");
        assert_eq!(read(&directory, "mod areas;\n"), None);
    }
}
