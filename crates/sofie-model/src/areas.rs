use std::path::Path;

use syn::ext::IdentExt;
use syn::{Expr, GenericArgument, ImplItem, ItemImpl, ItemStruct, PathArguments, Type};

use crate::area_arguments::AreaArguments;
use crate::handlers::HandlerScope;
use crate::naming::snake_case;
use crate::syntax::{is_attribute, last_name, line_of, segments, string_literal, type_last_name};
use crate::{AreaClient, AreaDefinition, AreaMount, ModelError};

pub(crate) fn area_definition(
    implementation: &ItemImpl,
    file: &Path,
    scope: &HandlerScope,
) -> Result<Option<AreaDefinition>, ModelError> {
    if implemented_trait(implementation).as_deref() != Some("Area") {
        return Ok(None);
    }
    let line = line_of(implementation);
    let error = |message: &str| ModelError::new(file, line, message);
    let Type::Path(self_type) = implementation.self_ty.as_ref() else {
        return Err(error("write `impl Area for TypeName` beside the type"));
    };
    let Some(type_name) = self_type.path.get_ident() else {
        return Err(error(
            "write `impl Area for TypeName` beside the type, naming it without a path",
        ));
    };
    let name = literal_constant(implementation, "NAME").ok_or_else(|| {
        error("an area needs `const NAME: &'static str = \"folder\";` with a literal name")
    })?;
    let client = match constant_value(implementation, "CLIENT") {
        None => AreaClient::Html,
        Some(Expr::Path(path)) => area_client(last_name(&path.path).as_deref()).map_err(error)?,
        Some(_) => return Err(error("write `CLIENT` as `Client::Svelte`")),
    };
    let mut type_path = scope.module_path().to_vec();
    type_path.push(type_name.to_string());
    let principal = associated_type(implementation, "Principal").map_or_default(segments);
    let principal_path = qualified_or_written(scope, &principal);
    Ok(Some(AreaDefinition {
        name,
        type_path,
        prefix: literal_constant(implementation, "PREFIX"),
        client,
        principal,
        principal_path,
        implements_member_area: false,
        opens_sign_up: false,
        home: None,
        mounts: Vec::new(),
        file: file.to_path_buf(),
        line,
    }))
}

fn area_client(name: Option<&str>) -> Result<AreaClient, &'static str> {
    match name {
        Some("Html") => Ok(AreaClient::Html),
        Some("Svelte") => Ok(AreaClient::Svelte),
        Some("React") => Err(
            "`Client::React` is not supported: the framework's web toolchain has no React \
             adapter; use `Client::Svelte`",
        ),
        _ => Err("`CLIENT` is `Client::Html` or `Client::Svelte`"),
    }
}

/// Behind two globs the type is unknown; the path as written is the best guess left.
fn qualified_or_written(scope: &HandlerScope, written: &[String]) -> Vec<String> {
    scope
        .qualified(written)
        .unwrap_or_else(|_| written.to_vec())
}

/// `#[sofie::area(…)]` on the struct, as its macro reads it; none on any other struct.
pub(crate) fn area_arguments(
    structure: &ItemStruct,
    file: &Path,
) -> Result<Option<AreaArguments>, ModelError> {
    let Some(attribute) = structure
        .attrs
        .iter()
        .find(|attribute| is_attribute(attribute, "area"))
    else {
        return Ok(None);
    };
    let type_name = snake_case(&structure.ident.unraw().to_string());
    let error = |error: syn::Error| ModelError::new(file, line_of(attribute), error.to_string());
    let arguments = &attribute.meta.require_list().map_err(error)?.tokens;
    AreaArguments::read(arguments.clone(), &type_name)
        .map(Some)
        .map_err(error)
}

pub(crate) fn attributed_area(
    structure: &ItemStruct,
    file: &Path,
    scope: &HandlerScope,
) -> Result<Option<AreaDefinition>, ModelError> {
    let Some(arguments) = area_arguments(structure, file)? else {
        return Ok(None);
    };
    let line = line_of(&structure.ident);
    let error = |message: String| ModelError::new(file, line, message);
    let client = match &arguments.client {
        None => AreaClient::Html,
        Some(client) => {
            area_client(Some(&client.to_string())).map_err(|message| error(message.to_owned()))?
        }
    };
    let mut type_path = scope.module_path().to_vec();
    type_path.push(structure.ident.to_string());
    let own = [&["crate".to_owned()][..], &type_path].concat();
    let principal = segments(&arguments.principal);
    let principal_path = qualified_or_written(scope, &principal);
    let mounts = arguments
        .mounts
        .iter()
        .map(|mount| area_mount(mount, &own, scope).map_err(error))
        .collect::<Result<_, _>>()?;
    Ok(Some(AreaDefinition {
        name: arguments.name,
        type_path,
        prefix: Some(arguments.prefix),
        client,
        principal,
        principal_path,
        implements_member_area: false,
        opens_sign_up: arguments.sign_up.is_some(),
        home: arguments.home,
        mounts,
        file: file.to_path_buf(),
        line,
    }))
}

fn area_mount(
    mount: &syn::Path,
    own: &[String],
    scope: &HandlerScope,
) -> Result<AreaMount, String> {
    let function = scope.qualified(&segments(mount))?;
    let areas = match mount.segments.last().map(|last| &last.arguments) {
        Some(PathArguments::AngleBracketed(arguments)) => arguments
            .args
            .iter()
            .map(|argument| mounted_area(argument, own, scope))
            .collect::<Result<_, _>>()?,
        _ => Vec::new(),
    };
    Ok(AreaMount { function, areas })
}

fn mounted_area(
    argument: &GenericArgument,
    own: &[String],
    scope: &HandlerScope,
) -> Result<Vec<String>, String> {
    match argument {
        GenericArgument::Type(Type::Infer(_)) => Ok(vec!["_".to_owned()]),
        GenericArgument::Type(Type::Path(path)) if path.path.is_ident("Self") => Ok(own.to_vec()),
        GenericArgument::Type(Type::Path(path)) => scope.qualified(&segments(&path.path)),
        _ => Err("a mounted route function takes areas, as `routes::<_, Other>`".to_owned()),
    }
}

pub(crate) fn implementing(implementation: &ItemImpl, trait_name: &str) -> Option<String> {
    if implemented_trait(implementation).as_deref() != Some(trait_name) {
        return None;
    }
    type_last_name(&implementation.self_ty)
}

pub(crate) fn implemented_trait(implementation: &ItemImpl) -> Option<String> {
    last_name(&implementation.trait_.as_ref()?.0)
}

fn literal_constant(implementation: &ItemImpl, name: &str) -> Option<String> {
    constant_value(implementation, name).and_then(string_literal)
}

pub(crate) fn constant_value<'file>(
    implementation: &'file ItemImpl,
    name: &str,
) -> Option<&'file Expr> {
    implementation.items.iter().find_map(|item| match item {
        ImplItem::Const(constant) if constant.ident == name => Some(&constant.expr),
        _ => None,
    })
}

pub(crate) fn associated_type<'file>(
    implementation: &'file ItemImpl,
    name: &str,
) -> Option<&'file syn::Path> {
    implementation.items.iter().find_map(|item| match item {
        ImplItem::Type(alias) if alias.ident == name => match &alias.ty {
            Type::Path(path) => Some(&path.path),
            _ => None,
        },
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::area_definition;
    use crate::AreaClient;
    use crate::handlers::HandlerScope;

    #[test]
    fn the_attribute_reads_as_its_macro_expands_it() {
        assert_eq!(
            include_str!("area_arguments.rs"),
            include_str!("../../sofie-macros/src/area_arguments.rs")
        );
    }

    fn client_of(constant: &str) -> Result<AreaClient, String> {
        let implementation: syn::ItemImpl = syn::parse_str(&format!(
            "impl Area for Member {{ const NAME: &'static str = \"member\"; {constant} }}"
        ))
        .unwrap();
        area_definition(
            &implementation,
            Path::new("area.rs"),
            &HandlerScope::new(Vec::new(), &[]),
        )
        .map(|definition| definition.unwrap().client)
        .map_err(|error| error.to_string())
    }

    #[test]
    fn an_area_names_its_client_or_is_html() {
        assert_eq!(client_of(""), Ok(AreaClient::Html));
        assert_eq!(
            client_of("const CLIENT: Client = Client::Svelte;"),
            Ok(AreaClient::Svelte)
        );
        let react = client_of("const CLIENT: sofie::http::Client = sofie::http::Client::React;");
        assert!(react.unwrap_err().contains("no React adapter"));
        assert!(client_of("const CLIENT: Client = Client::Vue;").is_err());
    }
}
