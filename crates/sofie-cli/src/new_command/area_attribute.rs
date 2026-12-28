//! `#[sofie::area(…)]` as the generators write it: rustfmt leaves its arguments as they are.

use std::ops::Range;

use proc_macro2::{TokenStream, TokenTree};
use syn::spanned::Spanned;
use syn::{Attribute, Item};

const MAX_WIDTH: usize = 100;
const INDENT: &str = "    ";
const MOUNT: &str = "mount";

pub(super) fn area_attribute(arguments: &[String], mounts: &[String]) -> String {
    let mut lines = arguments.to_vec();
    if !mounts.is_empty() {
        lines.push(format!("{MOUNT}({})", mounts.join(", ")));
    }
    let on_one_line = format!("#[sofie::area({})]", lines.join(", "));
    if on_one_line.len() <= MAX_WIDTH {
        return on_one_line;
    }
    if let Some(last) = lines.last_mut()
        && !mounts.is_empty()
        && INDENT.len() + last.len() > MAX_WIDTH
    {
        let separator = format!(",\n{INDENT}{INDENT}");
        *last = format!(
            "{MOUNT}(\n{INDENT}{INDENT}{},\n{INDENT})",
            mounts.join(&separator)
        );
    }
    format!(
        "#[sofie::area(\n{INDENT}{}\n)]",
        lines.join(&format!(",\n{INDENT}"))
    )
}

/// The struct's `#[sofie::area(…)]`, when that is what defines the area.
fn attribute_of<'file>(file: &'file syn::File, type_name: &str) -> Option<&'file Attribute> {
    file.items.iter().find_map(|item| match item {
        Item::Struct(structure) if structure.ident == type_name => {
            structure.attrs.iter().find(|attribute| {
                attribute
                    .path()
                    .segments
                    .last()
                    .is_some_and(|name| name.ident == "area")
            })
        }
        _ => None,
    })
}

pub(super) fn has_attribute(text: &str, type_name: &str) -> bool {
    syn::parse_file(text).is_ok_and(|file| attribute_of(&file, type_name).is_some())
}

/// `text` with `mounted` last in the area's `mount(…)`; none when the attribute holds a
/// comment, which writing it anew would lose.
pub(super) fn with_mount(text: &str, type_name: &str, mounted: &str) -> Option<String> {
    let file = syn::parse_file(text).ok()?;
    let attribute = attribute_of(&file, type_name)?;
    let Range { start, end } = attribute.span().byte_range();
    if text[start..end].contains("//") || text[start..end].contains("/*") {
        return None;
    }
    let mut arguments = Vec::new();
    let mut mounts = Vec::new();
    for argument in separated(attribute.meta.require_list().ok()?.tokens.clone()) {
        match argument.as_slice() {
            [TokenTree::Ident(key), TokenTree::Group(mounted)] if key == MOUNT => {
                mounts = separated(mounted.stream())
                    .iter()
                    .map(|mount| written(text, mount))
                    .collect();
            }
            _ => arguments.push(written(text, &argument)),
        }
    }
    mounts.push(mounted.to_owned());
    let attribute = area_attribute(&arguments, &mounts);
    Some(format!("{}{attribute}{}", &text[..start], &text[end..]))
}

/// The arguments between the commas no `<…>` encloses.
fn separated(tokens: TokenStream) -> Vec<Vec<TokenTree>> {
    let mut arguments = vec![Vec::new()];
    let mut depth = 0_usize;
    for token in tokens {
        if let TokenTree::Punct(punct) = &token {
            match punct.as_char() {
                '<' => depth += 1,
                '>' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => {
                    arguments.push(Vec::new());
                    continue;
                }
                _ => {}
            }
        }
        if let Some(argument) = arguments.last_mut() {
            argument.push(token);
        }
    }
    arguments.retain(|argument| !argument.is_empty());
    arguments
}

fn written(text: &str, tokens: &[TokenTree]) -> String {
    let start = tokens
        .first()
        .map_or(0, |token| token.span().byte_range().start);
    let end = tokens
        .last()
        .map_or(start, |token| token.span().byte_range().end);
    text[start..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::{has_attribute, with_mount};

    #[test]
    fn a_mount_joins_the_attribute_on_one_line_while_it_fits() {
        let area = "use sofie_identity::Account;\n\n/// Shoppers.\n\
                    #[sofie::area(principal = Account, sign_up)]\npub struct Member;\n";

        let once = with_mount(area, "Member", "sofie_identity::sessions::routes").unwrap();
        assert_eq!(
            once,
            "use sofie_identity::Account;\n\n/// Shoppers.\n\
             #[sofie::area(principal = Account, sign_up, mount(sofie_identity::sessions::routes))]\n\
             pub struct Member;\n"
        );

        let twice = with_mount(&once, "Member", "sofie_tenancy::member_routes::<_, Team>").unwrap();
        let expected = "#[sofie::area(\n    principal = Account,\n    sign_up,\n    \
                        mount(sofie_identity::sessions::routes, sofie_tenancy::member_routes::<_, Team>)\n\
                        )]\npub struct Member;\n";
        assert!(twice.ends_with(expected), "{twice}");

        let more = with_mount(&twice, "Member", "sofie_identity::passkeys::routes").unwrap();
        let expected = "    sign_up,\n    mount(\n        sofie_identity::sessions::routes,\n        \
                        sofie_tenancy::member_routes::<_, Team>,\n        \
                        sofie_identity::passkeys::routes,\n    )\n)]\npub struct Member;\n";
        assert!(more.ends_with(expected), "{more}");
    }

    #[test]
    fn an_attribute_with_a_comment_or_none_is_left_alone() {
        let commented =
            "#[sofie::area(\n    principal = Account, // shoppers\n)]\npub struct Member;\n";
        assert_eq!(with_mount(commented, "Member", "a::routes"), None);
        assert!(has_attribute(commented, "Member"));

        let implemented = "pub struct Member;\n\nimpl Area for Member {}\n";
        assert_eq!(with_mount(implemented, "Member", "a::routes"), None);
        assert!(!has_attribute(implemented, "Member"));
    }
}
