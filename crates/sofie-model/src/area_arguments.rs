//! What `#[sofie::area(…)]` says and what it leaves to the type's name. sofie-macros expands it
//! and sofie-model reads it without compiling, so each holds a copy and a test keeps them equal.

use quote::ToTokens;
use syn::parse::{Parse, ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::{Error, Ident, LitStr, Path, Result, Token, parenthesized};

const PUBLIC_PRINCIPAL: &str = "Visitor";
/// Those sofie-identity signs in on its own screens.
const MEMBER_PRINCIPALS: [&str; 2] = ["Account", "Permitted"];

pub(crate) struct AreaArguments {
    pub(crate) principal: Path,
    pub(crate) name: String,
    pub(crate) prefix: String,
    pub(crate) sign_in: String,
    pub(crate) sign_up: Option<String>,
    pub(crate) home: Option<String>,
    pub(crate) client: Option<Ident>,
    pub(crate) tokens: bool,
    pub(crate) mounts: Vec<Path>,
}

#[derive(Default)]
struct Written {
    principal: Option<Path>,
    name: Option<LitStr>,
    prefix: Option<LitStr>,
    sign_in: Option<LitStr>,
    sign_up: Option<SignUp>,
    home: Option<LitStr>,
    client: Option<Ident>,
    tokens: bool,
    mounts: Vec<Path>,
}

enum SignUp {
    BesidePrefix,
    At(LitStr),
}

impl AreaArguments {
    /// `type_name` is the struct's name in snake case.
    pub(crate) fn read(arguments: proc_macro2::TokenStream, type_name: &str) -> Result<Self> {
        written.parse2(arguments)?.with_defaults(type_name)
    }

    fn refuse_member_arguments(&self) -> Result<()> {
        let unread = match (&self.sign_up, &self.home) {
            (Some(_), _) => "sign_up",
            (None, Some(_)) => "home",
            (None, None) => return Ok(()),
        };
        Err(Error::new_spanned(
            &self.principal,
            format!(
                "`{unread}` is for an area sofie-identity signs members in to, whose principal is \
                 `Account` or `Permitted`"
            ),
        ))
    }

    fn refuse_repeated_mounts(&self) -> Result<()> {
        let written = |mount: &Path| mount.to_token_stream().to_string();
        for (index, mount) in self.mounts.iter().enumerate() {
            if self.mounts[..index]
                .iter()
                .any(|earlier| written(earlier) == written(mount))
            {
                return Err(Error::new_spanned(mount, "these routes are mounted twice"));
            }
        }
        Ok(())
    }
}

fn written(input: ParseStream) -> Result<Written> {
    let mut written = Written::default();
    let mut keys: Vec<Ident> = Vec::new();
    while !input.is_empty() {
        let key: Ident = input.parse()?;
        if keys.contains(&key) {
            return Err(Error::new(key.span(), format!("`{key}` is written twice")));
        }
        written.argument(&key, input)?;
        keys.push(key);
        if !input.is_empty() {
            input.parse::<Token![,]>()?;
        }
    }
    Ok(written)
}

impl Written {
    fn argument(&mut self, key: &Ident, input: ParseStream) -> Result<()> {
        match key.to_string().as_str() {
            "principal" => self.principal = Some(value(input)?),
            "name" => self.name = Some(value(input)?),
            "prefix" => self.prefix = Some(value(input)?),
            "sign_in" => self.sign_in = Some(value(input)?),
            "sign_up" => {
                self.sign_up = Some(if input.peek(Token![=]) {
                    SignUp::At(value(input)?)
                } else {
                    SignUp::BesidePrefix
                });
            }
            "home" => self.home = Some(value(input)?),
            "client" => self.client = Some(value(input)?),
            "tokens" => self.tokens = true,
            "mount" => {
                let mounted;
                parenthesized!(mounted in input);
                self.mounts = Punctuated::<Path, Token![,]>::parse_terminated(&mounted)?
                    .into_iter()
                    .collect();
            }
            _ => {
                return Err(Error::new(
                    key.span(),
                    "an area takes `principal`, `name`, `prefix`, `sign_in`, `sign_up`, `home`, \
                     `client`, `tokens` and `mount(…)`",
                ));
            }
        }
        Ok(())
    }

    fn with_defaults(self, type_name: &str) -> Result<AreaArguments> {
        let Some(principal) = self.principal else {
            return Err(Error::new(
                proc_macro2::Span::call_site(),
                "name who the area is for, such as `principal = Account`",
            ));
        };
        let principal_name = principal
            .segments
            .last()
            .map_or_default(|segment| segment.ident.to_string());
        let is_member = MEMBER_PRINCIPALS.contains(&principal_name.as_str());
        let name = self
            .name
            .map_or_else(|| type_name.to_owned(), |name| name.value());
        let prefix = self.prefix.map_or_else(
            || format!("/{}", name.replace('_', "-")),
            |prefix| prefix.value(),
        );
        let sign_in = match self.sign_in {
            Some(sign_in) => sign_in.value(),
            None if is_member => format!("{prefix}/sign-in"),
            None if principal_name == PUBLIC_PRINCIPAL => "/".to_owned(),
            None => {
                return Err(Error::new_spanned(
                    &principal,
                    format!(
                        "where a visitor without a `{principal_name}` is sent is the app's to say; add \
                         `sign_in = \"/path\"`"
                    ),
                ));
            }
        };
        let sign_up = self.sign_up.map(|sign_up| match sign_up {
            SignUp::BesidePrefix => format!("{prefix}/sign-up"),
            SignUp::At(path) => path.value(),
        });
        let area = AreaArguments {
            principal,
            name,
            prefix,
            sign_in,
            sign_up,
            home: self.home.map(|home| home.value()),
            client: self.client,
            tokens: self.tokens,
            mounts: self.mounts,
        };
        if !is_member {
            area.refuse_member_arguments()?;
        }
        if principal_name == PUBLIC_PRINCIPAL && area.tokens {
            return Err(Error::new_spanned(
                &area.principal,
                "`tokens` is for an area callers sign in to, and nobody signs in as a `Visitor`",
            ));
        }
        area.refuse_repeated_mounts()?;
        Ok(area)
    }
}

fn value<T: Parse>(input: ParseStream) -> Result<T> {
    input.parse::<Token![=]>()?;
    input.parse()
}
