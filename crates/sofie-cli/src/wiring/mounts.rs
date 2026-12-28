use proc_macro2::TokenStream;
use quote::quote;
use sofie_model::{App, AreaDefinition, AreaMount};

use super::{path, unbounded_length};
use crate::sorted;

/// Only the app's own modules' areas: a module split off serves its areas in its own app.
pub(super) fn mounts_function(app: &App) -> Option<TokenStream> {
    let mounts = sorted::by_text(
        app.modules
            .iter()
            .flat_map(|module| &module.defined_areas)
            .flat_map(|area| area.mounts.iter().map(|mounted| mount(area, mounted))),
    );
    if mounts.is_empty() {
        return None;
    }
    let unbounded_length = unbounded_length();
    Some(quote! {
        #unbounded_length
        fn mounted(app: App) -> App {
            app #(#mounts)*
        }
    })
}

fn mount(area: &AreaDefinition, mounted: &AreaMount) -> TokenStream {
    let area = path(&area.type_path.join("::"));
    let function = path(&mounted.function.join("::"));
    let owner = mounted.function.first();
    let areas = mounted.areas.iter().map(|area| path(&area.join("::")));
    let areas = (!mounted.areas.is_empty()).then(|| quote!(::<#(#areas),*>));
    quote!(.area::<#area>(#owner, #function #areas))
}
