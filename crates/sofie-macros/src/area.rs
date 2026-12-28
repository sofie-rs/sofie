use proc_macro2::TokenStream;
use quote::quote;
use syn::ext::IdentExt;
use syn::{Data, DeriveInput, Error, Result};

use crate::area_arguments::AreaArguments;
use crate::case::snake_case;

pub(crate) fn attribute(arguments: TokenStream, item: &TokenStream) -> TokenStream {
    let implemented = implemented(arguments, item).unwrap_or_else(Error::into_compile_error);
    quote!(#item #implemented)
}

fn implemented(arguments: TokenStream, item: &TokenStream) -> Result<TokenStream> {
    let input: DeriveInput = syn::parse2(item.clone())?;
    if !matches!(input.data, Data::Struct(_)) || !input.generics.params.is_empty() {
        return Err(Error::new_spanned(
            &input.ident,
            "an area is a plain struct, such as `pub struct Staff;`",
        ));
    }
    let ident = &input.ident;
    let area = AreaArguments::read(arguments, &snake_case(&ident.unraw().to_string()))?;
    let (principal, name, prefix, sign_in) =
        (&area.principal, &area.name, &area.prefix, &area.sign_in);
    let client = area.client.as_ref().map(
        |client| quote!(const CLIENT: ::sofie::http::Client = ::sofie::http::Client::#client;),
    );
    let tokens = area.tokens.then(|| {
        quote!(
            const TOKENS: bool = true;
        )
    });
    let sign_up = area.sign_up.as_ref().map(|path| {
        quote! {
            impl ::sofie_identity::SignUp for #ident {
                const PATH: &'static str = #path;
            }
        }
    });
    Ok(quote! {
        impl ::sofie::http::Area for #ident {
            const NAME: &'static str = #name;
            const PREFIX: &'static str = #prefix;
            const SIGN_IN: &'static str = #sign_in;
            #client
            #tokens
            type Principal = #principal;
        }
        #sign_up
    })
}

#[cfg(test)]
mod tests {
    use quote::quote;

    use super::attribute;

    fn refused(arguments: proc_macro2::TokenStream) -> String {
        attribute(
            arguments,
            &quote!(
                pub struct Staff;
            ),
        )
        .to_string()
    }

    #[test]
    fn the_type_names_what_the_attribute_leaves_out() {
        let expanded = attribute(
            quote!(principal = sofie_identity::Permitted),
            &quote!(
                pub struct BackOffice;
            ),
        );

        let expected = quote! {
            pub struct BackOffice;
            impl ::sofie::http::Area for BackOffice {
                const NAME: &'static str = "back_office";
                const PREFIX: &'static str = "/back-office";
                const SIGN_IN: &'static str = "/back-office/sign-in";
                type Principal = sofie_identity::Permitted;
            }
        };
        assert_eq!(expanded.to_string(), expected.to_string());
    }

    #[test]
    fn what_the_attribute_says_wins() {
        let expanded = attribute(
            quote!(
                principal = Account,
                name = "shopper",
                prefix = "",
                sign_in = "/enter",
                sign_up = "/join",
                client = Svelte,
                tokens,
            ),
            &quote!(
                pub struct Customer;
            ),
        );

        let expected = quote! {
            pub struct Customer;
            impl ::sofie::http::Area for Customer {
                const NAME: &'static str = "shopper";
                const PREFIX: &'static str = "";
                const SIGN_IN: &'static str = "/enter";
                const CLIENT: ::sofie::http::Client = ::sofie::http::Client::Svelte;
                const TOKENS: bool = true;
                type Principal = Account;
            }
            impl ::sofie_identity::SignUp for Customer {
                const PATH: &'static str = "/join";
            }
        };
        assert_eq!(expanded.to_string(), expected.to_string());
    }

    #[test]
    fn a_public_area_has_no_sign_in_and_another_principal_names_its_own() {
        let public = refused(quote!(principal = Visitor));
        assert!(
            public.contains("SIGN_IN : & 'static str = \"/\""),
            "{public}"
        );

        let own = refused(quote!(principal = Driver));
        assert!(own.contains("without a `Driver`"), "{own}");
        assert!(own.starts_with("pub struct Staff ;"), "{own}");
    }

    #[test]
    fn arguments_that_would_do_nothing_are_refused() {
        for (arguments, message) in [
            (quote!(), "name who the area is for"),
            (quote!(principal = Visitor, sign_up), "`sign_up` is for"),
            (quote!(principal = Visitor, home = "/x"), "`home` is for"),
            (quote!(principal = Visitor, tokens), "`tokens` is for"),
            (quote!(principal = Account, prefx = "/x"), "an area takes"),
            (quote!(principal = Account, tokens, tokens), "written twice"),
            (
                quote!(principal = Account, mount(a::routes, a::routes)),
                "mounted twice",
            ),
        ] {
            let refused = refused(arguments);
            assert!(refused.contains(message), "{message}: {refused}");
        }
    }
}
