//! A module's own cookies, kept before anyone signs in (decision 58).

use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use http::HeaderValue;
use sofie_auth::SigningKeys;
use sofie_core::{Error, Result, unpoisoned};
use sofie_db::Resolve;

use crate::{AppName, Area, RequestContext, Writing};

/// Browsers keep a cookie at most 400 days (RFC 6265bis).
const MAX_AGE_LIMIT: Duration = Duration::from_hours(400 * 24);
/// Browsers drop a cookie past 4096 bytes, its name and attributes included.
const SEALED_LIMIT: usize = 3500;

/// A cookie a module keeps, named in `Module::cookies`; a name it did not declare is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppCookie {
    name: &'static str,
    max_age: Duration,
}

impl AppCookie {
    #[must_use]
    pub const fn new(name: &'static str, max_age: Duration) -> Self {
        Self { name, max_age }
    }
}

#[derive(Debug, Default)]
pub(crate) struct DeclaredCookies {
    by_module: HashMap<&'static str, Vec<AppCookie>>,
}

impl DeclaredCookies {
    pub(crate) fn of(declared: &[(&'static str, AppCookie)]) -> Result<Self> {
        let mut by_module: HashMap<&'static str, Vec<AppCookie>> = HashMap::new();
        for (module, cookie) in declared {
            refuse_unfit(module, cookie)?;
            let cookies = by_module.entry(module).or_default();
            if cookies.iter().any(|known| known.name == cookie.name) {
                return Err(Error::internal_message(format!(
                    "module `{module}` declares the cookie `{}` twice",
                    cookie.name
                )));
            }
            cookies.push(*cookie);
        }
        Ok(Self { by_module })
    }

    fn declared(&self, module: &str, name: &str) -> Result<AppCookie> {
        self.by_module
            .get(module)
            .and_then(|cookies| cookies.iter().find(|cookie| cookie.name == name))
            .copied()
            .ok_or_else(|| {
                Error::internal_message(format!(
                    "module `{module}` reads or writes the cookie `{name}`, which its \
                     `Module::cookies` does not declare"
                ))
            })
    }
}

fn refuse_unfit(module: &str, cookie: &AppCookie) -> Result<()> {
    let name = cookie.name;
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return Err(Error::internal_message(format!(
            "module `{module}` declares the cookie `{name}`; a cookie name is ASCII letters, \
             digits and `_`"
        )));
    }
    if cookie.max_age.is_zero() || cookie.max_age > MAX_AGE_LIMIT {
        return Err(Error::internal_message(format!(
            "module `{module}` keeps the cookie `{name}` for {:?}; browsers keep one between \
             a second and 400 days",
            cookie.max_age
        )));
    }
    Ok(())
}

/// Written once the action has committed; sealed per cookie, so a client can neither read,
/// forge nor move a value.
pub struct Cookies<M = Writing> {
    module: &'static str,
    app: AppName,
    declared: Arc<DeclaredCookies>,
    keys: Arc<SigningKeys>,
    received: Arc<[HeaderValue]>,
    writes: Arc<Mutex<Vec<HeaderValue>>>,
    kind: PhantomData<fn() -> M>,
}

impl<M> Cookies<M> {
    pub fn get(&self, name: &str) -> Result<Option<String>> {
        self.declared.declared(self.module, name)?;
        let wire = self.wire_name(name);
        let Some(sealed) = crate::cookie::named_in(self.received.iter(), &wire) else {
            return Ok(None);
        };
        let opened = self.keys.open_value(&self.purpose(name), sealed);
        Ok(opened.and_then(|plain| String::from_utf8(plain).ok()))
    }

    fn wire_name(&self, name: &str) -> String {
        format!("__Host-{}-{}.{name}", self.app.as_str(), self.module)
    }

    fn purpose(&self, name: &str) -> String {
        format!("cookie {}.{name}", self.module)
    }
}

impl Cookies<Writing> {
    pub fn set(&self, name: &str, value: &str) -> Result<()> {
        let cookie = self.declared.declared(self.module, name)?;
        let sealed = self
            .keys
            .seal_value(&self.purpose(name), value.as_bytes())?;
        if sealed.len() > SEALED_LIMIT {
            return Err(Error::internal_message(format!(
                "the cookie `{name}` of module `{}` holds {} bytes once sealed, more than \
                 browsers keep",
                self.module,
                sealed.len()
            )));
        }
        let max_age = i64::try_from(cookie.max_age.as_secs()).unwrap_or(i64::MAX);
        self.write(crate::cookie::set(&self.wire_name(name), &sealed, max_age)?);
        Ok(())
    }

    pub fn remove(&self, name: &str) -> Result<()> {
        self.declared.declared(self.module, name)?;
        self.write(crate::cookie::set(&self.wire_name(name), "", 0)?);
        Ok(())
    }

    fn write(&self, cookie: HeaderValue) {
        unpoisoned::lock(&self.writes).push(cookie);
    }
}

/// What one request brought of the app's cookies and what its `Cookies` write.
#[derive(Clone, Default)]
pub(crate) struct RequestCookies {
    received: Arc<[HeaderValue]>,
    declared: Arc<DeclaredCookies>,
    writes: Arc<Mutex<Vec<HeaderValue>>>,
}

impl RequestCookies {
    pub(crate) fn opened(headers: &http::HeaderMap, declared: &Arc<DeclaredCookies>) -> Self {
        Self {
            received: headers
                .get_all(http::header::COOKIE)
                .iter()
                .cloned()
                .collect(),
            declared: Arc::clone(declared),
            writes: Arc::default(),
        }
    }

    pub(crate) fn taken_writes(&self) -> Vec<HeaderValue> {
        std::mem::take(&mut *unpoisoned::lock(&self.writes))
    }
}

impl<A: Area, M> Resolve<RequestContext<A, M>> for Cookies<M> {
    fn resolve(context: &mut RequestContext<A, M>) -> impl Future<Output = Result<Self>> + Send {
        let matched = &context.matched;
        let cookies = context.session().app_cookies();
        std::future::ready(Ok(Self {
            module: matched.module,
            app: matched.app,
            declared: Arc::clone(&cookies.declared),
            keys: Arc::clone(&matched.keys),
            received: Arc::clone(&cookies.received),
            writes: Arc::clone(&cookies.writes),
            kind: PhantomData,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: Duration = Duration::from_hours(24);

    #[test]
    fn a_name_twice_or_unfit_is_refused_at_boot() {
        let twice = [
            ("shop", AppCookie::new("consent", DAY)),
            ("shop", AppCookie::new("consent", DAY)),
        ];
        let unfit = [("shop", AppCookie::new("my-cookie", DAY))];
        let forever = [("shop", AppCookie::new("consent", DAY * 401))];

        assert!(DeclaredCookies::of(&twice).is_err());
        assert!(DeclaredCookies::of(&unfit).is_err());
        assert!(DeclaredCookies::of(&forever).is_err());
    }

    #[test]
    fn a_cookie_is_declared_per_module() {
        let declared = DeclaredCookies::of(&[("shop", AppCookie::new("consent", DAY))]).unwrap();

        assert!(declared.declared("shop", "consent").is_ok());
        assert!(declared.declared("blog", "consent").is_err());
        assert!(declared.declared("shop", "cart").is_err());
    }
}
