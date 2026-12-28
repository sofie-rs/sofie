use sofie::prelude::*;
use tracker_contract::area::Staff;

pub fn routes(routes: &mut Routes<Staff>) {
    routes.page("/home", "home");
}
