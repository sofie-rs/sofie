use sofie_identity::{Account, Permitted};
use sofie_tenancy::{Organization, OrganizationArea};

#[sofie::area(
    principal = Permitted,
    mount(
        sofie_content::admin_routes,
        sofie_identity::impersonation::routes::<_, Member>,
    )
)]
pub struct Staff;

#[sofie::area(
    principal = Account,
    sign_up,
    home = "/member/organizations",
    mount(
        sofie_identity::impersonation::stop_routes::<_, Staff>,
        sofie_tenancy::member_routes::<_, Team>,
    )
)]
pub struct Member;

#[sofie::area(
    principal = Organization,
    sign_in = "/member/organizations",
    mount(
        sofie_tenancy::organization_routes::<_, Member>,
        sofie_webhooks::routes,
    )
)]
pub struct Team;

impl OrganizationArea for Team {
    const HOME: &'static str = "/team/tasks";
}
