use proc_macro2::TokenStream;
use quote::quote;
use syn::DeriveInput;

/// Through the facade's serde, so a contract crate needs no serde dependency of its own.
pub(crate) fn attribute(arguments: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    if !arguments.is_empty() {
        return Err(syn::Error::new_spanned(
            arguments,
            "write a bare `#[sofie::dto]`: it only brings serde",
        ));
    }
    let input: DeriveInput = syn::parse2(item)?;
    Ok(quote! {
        #[derive(::sofie::serde::Deserialize, ::sofie::serde::Serialize)]
        #[serde(crate = "::sofie::serde")]
        #input
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order() -> TokenStream {
        quote!(
            pub struct Order {
                pub id: u64,
            }
        )
    }

    #[test]
    fn a_dto_derives_serde_through_the_facade() {
        let expanded = attribute(TokenStream::new(), order()).unwrap().to_string();
        assert!(
            expanded.contains(
                &quote!(#[derive(::sofie::serde::Deserialize, ::sofie::serde::Serialize)])
                    .to_string()
            ),
            "{expanded}"
        );
        assert!(
            expanded.contains(&quote!(#[serde(crate = "::sofie::serde")]).to_string()),
            "{expanded}"
        );
        assert!(expanded.contains("pub struct Order"), "{expanded}");
    }

    #[test]
    fn arguments_are_refused() {
        let error = attribute(quote!(rename_all = "camelCase"), order()).unwrap_err();
        assert!(
            error.to_string().contains("bare `#[sofie::dto]`"),
            "{error}"
        );
    }

    #[test]
    fn a_function_is_refused() {
        assert!(
            attribute(
                TokenStream::new(),
                quote!(
                    pub fn order() {}
                )
            )
            .is_err()
        );
    }
}
