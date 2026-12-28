#[cfg(feature = "engine")]
use sofie_db::{Outcome, ReadOnly, Reply};

use crate::area::Area;
use crate::routes::{Route, View};

/// Each action saying nothing of its answer is given it once its area's routes are all added.
pub(crate) fn settle<A: Area>(mut routes: Vec<Route>, into: &mut Vec<Route>) {
    for index in 0..routes.len() {
        if matches!(routes[index].view, View::Unsaid) {
            routes[index].view = nearest_screen(&routes[index], &routes, A::PREFIX);
        }
    }
    into.append(&mut routes);
}

#[cfg(not(feature = "engine"))]
fn nearest_screen(_action: &Route, _routes: &[Route], _prefix: &str) -> View {
    View::Json
}

/// Not the area's front page, which is above everything. `sofie_model` finds the same one.
#[cfg(feature = "engine")]
fn nearest_screen(action: &Route, routes: &[Route], prefix: &str) -> View {
    let mut above = action.path.as_str();
    while above.len() > prefix.len() {
        if routes.iter().any(|page| shows(page, action, above)) {
            return View::Above(above.to_owned());
        }
        above = above.rfind('/').map_or("", |end| &above[..end]);
    }
    View::Json
}

/// A signed link opens only its own path, so a signed screen above is no place to return to.
#[cfg(feature = "engine")]
fn shows(page: &Route, action: &Route, path: &str) -> bool {
    #[cfg(feature = "signed-links")]
    if page.rules.signed && !(action.rules.signed && action.path == path) {
        return false;
    }
    page.path == path
        && matches!(page.view, View::Screen(_))
        && page.audience.area == action.audience.area
}

#[cfg(feature = "engine")]
pub(crate) struct NoData;

#[cfg(feature = "engine")]
impl Outcome for NoData {
    fn reply(self) -> sofie_core::Result<Reply> {
        Ok(Reply::Json(serde_json::json!({})))
    }
}

#[cfg(feature = "engine")]
impl ReadOnly for NoData {}

#[cfg(feature = "engine")]
pub(crate) async fn no_data() -> sofie_core::Result<NoData> {
    Ok(NoData)
}
