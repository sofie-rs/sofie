use proc_macro2::{Ident, TokenStream};
use quote::{ToTokens as _, quote, quote_spanned};
use syn::ext::IdentExt;
use syn::spanned::Spanned;
use syn::{Attribute, Data, DeriveInput, Fields, Path, Token, Variant};

use crate::case::screaming_snake_case;
use crate::serialize::serde_impls;
use crate::shape::{attributes_named, reject_generics};

struct State<'a> {
    ident: &'a Ident,
    name: String,
    next: Option<Vec<Move>>,
}

struct Move {
    target: Ident,
    action: Option<Action>,
}

#[derive(Clone)]
struct Action {
    name: Ident,
    raises: Option<Path>,
}

pub(crate) fn derive(input: &DeriveInput) -> syn::Result<TokenStream> {
    reject_generics(input, "Enum")?;
    let Data::Enum(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "`#[derive(Enum)]` applies to enums only",
        ));
    };
    let states = data
        .variants
        .iter()
        .map(state)
        .collect::<syn::Result<Vec<_>>>()?;
    check_names(&states)?;
    check_targets(&states)?;
    let ident = &input.ident;
    let variants = variants_impl(ident, &states);
    let conversions = conversion_impls(ident, &states);
    let present = present_impl(ident, &states);
    let actions = action_functions(input, &states)?;
    #[cfg(feature = "fixtures")]
    let present = {
        let fixture = crate::fixture::enum_fixture(ident);
        quote!(#present #fixture)
    };
    Ok(quote! { #variants #conversions #present #actions })
}

fn state(variant: &Variant) -> syn::Result<State<'_>> {
    if !matches!(variant.fields, Fields::Unit) {
        return Err(syn::Error::new_spanned(
            variant,
            "`#[derive(Enum)]` supports unit variants only",
        ));
    }
    check_tone(variant)?;
    Ok(State {
        ident: &variant.ident,
        name: screaming_snake_case(&variant.ident.unraw().to_string()),
        next: transition_targets(variant)?,
    })
}

fn check_tone(variant: &Variant) -> syn::Result<()> {
    for attribute in attributes_named(&variant.attrs, "tone") {
        let tone: Ident = attribute.parse_args()?;
        if !TONES.contains(&tone.to_string().as_str()) {
            return Err(syn::Error::new_spanned(
                tone,
                format!("a tone is one of {}", TONES.join(", ")),
            ));
        }
    }
    Ok(())
}

const TONES: [&str; 5] = ["neutral", "info", "success", "warning", "danger"];

fn transition_targets(variant: &Variant) -> syn::Result<Option<Vec<Move>>> {
    let mut attributes = attributes_named(&variant.attrs, "to").peekable();
    if attributes.peek().is_none() {
        return Ok(None);
    }
    let mut moves: Vec<Move> = Vec::new();
    for attribute in attributes {
        for listed in moves_of(attribute)? {
            if moves.iter().any(|earlier| earlier.target == listed.target) {
                return Err(syn::Error::new_spanned(
                    &listed.target,
                    format!("`{}` is listed twice for this variant", listed.target),
                ));
            }
            moves.push(listed);
        }
    }
    Ok(Some(moves))
}

fn moves_of(attribute: &Attribute) -> syn::Result<Vec<Move>> {
    let mut targets = Vec::new();
    let mut action = None;
    let mut raises = None;
    attribute.parse_nested_meta(|meta| {
        if meta.path.is_ident("action") && meta.input.peek(Token![=]) {
            action = Some(meta.value()?.call(Ident::parse_any)?);
        } else if meta.path.is_ident("raises") && meta.input.peek(Token![=]) {
            raises = Some(meta.value()?.parse::<Path>()?);
        } else {
            targets.push(meta.path.require_ident()?.clone());
        }
        Ok(())
    })?;
    if targets.is_empty() {
        return Err(syn::Error::new_spanned(
            attribute,
            "`#[to(…)]` needs at least one variant; leave it out for a terminal state",
        ));
    }
    let action = match (action, raises) {
        (Some(name), raises) => Some(Action { name, raises }),
        (None, Some(raises)) => {
            return Err(syn::Error::new_spanned(
                raises,
                "`raises` is the event of a move's `action`; a method written by hand raises its own",
            ));
        }
        (None, None) => None,
    };
    if action.is_some() && targets.len() > 1 {
        return Err(syn::Error::new_spanned(
            attribute,
            "an `action` makes one move; give each target with one a `#[to(…)]` of its own",
        ));
    }
    Ok(targets
        .into_iter()
        .map(|target| Move {
            target,
            action: action.clone(),
        })
        .collect())
}

/// `HttpError` and `HTTPError` both store as `HTTP_ERROR`, so one would read back as the other.
fn check_names(states: &[State]) -> syn::Result<()> {
    for (index, state) in states.iter().enumerate() {
        if let Some(earlier) = states[..index]
            .iter()
            .find(|earlier| earlier.name == state.name)
        {
            return Err(syn::Error::new_spanned(
                state.ident,
                format!(
                    "`{}` and `{}` both store as `{}`; rename one",
                    earlier.ident, state.ident, state.name
                ),
            ));
        }
    }
    Ok(())
}

fn check_targets(states: &[State]) -> syn::Result<()> {
    let moves = states.iter().flat_map(|state| state.next.iter().flatten());
    for Move { target, .. } in moves {
        if !states.iter().any(|state| state.ident == target) {
            return Err(syn::Error::new_spanned(
                target,
                format!("`{target}` is not a variant of this enum"),
            ));
        }
    }
    Ok(())
}

fn variants_impl(ident: &Ident, states: &[State]) -> TokenStream {
    let type_name = ident.to_string();
    let path = enum_path(ident);
    let variants = states.iter().map(|state| state.ident);
    let names = states.iter().map(|state| &state.name);
    let edges = states.iter().flat_map(|state| {
        let from = state.ident;
        state
            .next
            .iter()
            .flatten()
            .map(move |Move { target, .. }| quote! { (Self::#from, Self::#target) })
    });
    let spanned_ident = quote_spanned!(ident.span() => #ident);
    quote! {
        impl ::sofie::core::variants::Variants for #spanned_ident {
            const TYPE: &'static str = #type_name;
            const PATH: &'static str = #path;
            const VARIANTS: &'static [(&'static str, Self)] = &[#((#names, Self::#variants)),*];
            const TRANSITIONS: &'static [(Self, Self)] = &[#(#edges),*];
        }
    }
}

fn conversion_impls(ident: &Ident, states: &[State]) -> TokenStream {
    let names = states.iter().map(|state| &state.name);
    let serde = serde_impls(ident, &quote!(::sofie::core::variants), &quote!(*self));
    let moves = moves(ident, states);
    quote! {
        impl ::sofie::core::Cast for #ident {
            const COLUMNS: &'static [::sofie::core::ColumnSpec] = &[
                ::sofie::core::variants::COLUMNS[0].with_values(&[#(#names),*]),
            ];
            #moves

            fn encode(&self, out: &mut ::std::vec::Vec<::sofie::core::SqlValue>) {
                ::sofie::core::variants::encode(*self, out);
            }

            fn decode(row: &mut dyn ::sofie::core::ColumnReader) -> ::sofie::core::Result<Self> {
                ::sofie::core::variants::decode(row)
            }
        }

        #serde

        impl ::sofie::core::Show for #ident {
            fn show(&self) -> ::sofie::core::Shown<'_> { ::sofie::core::Shown::Text(::sofie::core::variants::Variants::name(*self)) }
        }
    }
}

/// A static list per variant, so reading where a value may move allocates nothing.
/// A literal, so a `Targets` naming it is promoted to a `'static` borrow.
fn enum_path(ident: &Ident) -> TokenStream {
    let type_name = ident.to_string();
    quote!(::core::concat!(::core::module_path!(), "::", #type_name))
}

fn moves(ident: &Ident, states: &[State]) -> TokenStream {
    if states.iter().all(|state| state.next.is_none()) {
        return TokenStream::new();
    }
    let path = enum_path(ident);
    let arms = states.iter().map(|state| {
        let variant = state.ident;
        let targets = state
            .next
            .iter()
            .flatten()
            .map(|listed| screaming_snake_case(&listed.target.unraw().to_string()));
        quote!(Self::#variant => &::sofie::core::moves::Targets { of: #path, states: &[#(#targets),*] })
    });
    quote! {
        const MOVES: ::core::option::Option<::sofie::core::moves::Moves<Self>> =
            ::core::option::Option::Some(|value| ::core::option::Option::Some(match value { #(#arms,)* }));
    }
}

struct Handler<'a> {
    action: &'a Action,
    from: Vec<&'a str>,
    target: &'a Ident,
}

/// States sharing an action's name share its handler, so they must agree on what it does.
fn handlers<'a>(states: &'a [State]) -> syn::Result<Vec<Handler<'a>>> {
    let mut handlers: Vec<Handler<'a>> = Vec::new();
    for state in states {
        for Move { target, action } in state.next.iter().flatten() {
            let Some(action) = action else { continue };
            let Some(earlier) = handlers
                .iter_mut()
                .find(|handler| handler.action.name == action.name)
            else {
                handlers.push(Handler {
                    action,
                    from: vec![&state.name],
                    target,
                });
                continue;
            };
            if earlier.target != target || raised(earlier.action) != raised(action) {
                return Err(syn::Error::new_spanned(
                    &action.name,
                    format!(
                        "`{}` is one action, so each state naming it moves to the same variant \
                         and raises the same event",
                        action.name
                    ),
                ));
            }
            earlier.from.push(&state.name);
        }
    }
    Ok(handlers)
}

fn raised(action: &Action) -> Option<String> {
    action
        .raises
        .as_ref()
        .map(|event| event.to_token_stream().to_string())
}

fn action_functions(input: &DeriveInput, states: &[State]) -> syn::Result<TokenStream> {
    let (ident, vis) = (&input.ident, &input.vis);
    let functions = handlers(states)?.into_iter().map(|handler| {
        let Handler {
            action: Action { name, raises },
            from,
            target,
        } = handler;
        let doc = format!("Moves the record to `{target}`.");
        let record = quote_spanned!(ident.span() => <#ident as ::sofie::db::State>::Record);
        let raise = raises.as_ref().map(|event| {
            let event = quote_spanned!(event.span() => <#event as ::core::convert::From<&#record>>::from(&*record));
            quote! {
                let event = #event;
                ::sofie::db::Aggregate::meta_mut(record).raise(event)?;
            }
        });
        quote! {
            #[doc = #doc]
            #[allow(clippy::unused_async, unused_variables)]
            #vis async fn #name(record: #record) -> ::sofie::core::Result<#record> {
                ::sofie::db::advance(
                    record,
                    |record| record.sofie_state(),
                    &[#(#from),*],
                    #ident::#target,
                    |record| {
                        #raise
                        ::core::result::Result::Ok(())
                    },
                )
            }
        }
    });
    Ok(quote!(#(#functions)*))
}

fn present_impl(ident: &Ident, states: &[State]) -> TokenStream {
    let names = states.iter().map(|state| &state.name);
    quote! {
        impl ::sofie::values::Present for #ident {
            const INPUT: ::sofie::values::Input = ::sofie::values::Input::select(&[#(#names),*]);
            const SEARCH: ::sofie::values::Search = ::sofie::values::Search::Exact;

            fn csv(&self) -> ::std::string::String {
                ::sofie::core::variants::Variants::name(*self).to_owned()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_variants_storing_one_name_are_refused() {
        let input: DeriveInput = syn::parse_quote! {
            enum Failure { HttpError, HTTPError }
        };
        let error = derive(&input).expect_err("both variants store as `HTTP_ERROR`");
        assert_eq!(
            error.to_string(),
            "`HttpError` and `HTTPError` both store as `HTTP_ERROR`; rename one"
        );
    }

    fn refusal(input: &DeriveInput) -> String {
        derive(input)
            .expect_err("the derive refuses it")
            .to_string()
    }

    #[test]
    fn states_sharing_an_action_share_its_handler() {
        let input: DeriveInput = syn::parse_quote! {
            pub enum Status {
                #[to(Paid, action = pay, raises = OrderPaid)]
                #[to(Cancelled, action = cancel)]
                Pending,
                #[to(Cancelled, action = cancel)]
                Paid,
                Cancelled,
            }
        };
        let expanded = derive(&input).unwrap().to_string();

        assert_eq!(expanded.matches("async fn cancel").count(), 1);
        assert!(
            expanded.contains("& [\"PENDING\" , \"PAID\"]"),
            "{expanded}"
        );
        assert_eq!(expanded.matches("async fn pay").count(), 1);
    }

    #[test]
    fn a_move_that_says_two_things_is_refused() {
        let two_targets = refusal(&syn::parse_quote! {
            enum Status { #[to(Paid, Cancelled, action = pay)] Pending, Paid, Cancelled }
        });
        let twice = refusal(&syn::parse_quote! {
            enum Status { #[to(Paid)] #[to(Paid, action = pay)] Pending, Paid }
        });
        let event_alone = refusal(&syn::parse_quote! {
            enum Status { #[to(Paid, raises = OrderPaid)] Pending, Paid }
        });
        let two_ends = refusal(&syn::parse_quote! {
            enum Status { #[to(Paid, action = go)] Pending, #[to(Pending, action = go)] Paid }
        });

        assert!(two_targets.contains("makes one move"), "{two_targets}");
        assert!(twice.contains("listed twice"), "{twice}");
        assert!(event_alone.contains("`raises`"), "{event_alone}");
        assert!(two_ends.contains("one action"), "{two_ends}");
    }
}
