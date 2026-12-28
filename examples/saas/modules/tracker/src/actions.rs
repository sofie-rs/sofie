use sofie::billing::{Billing, Checkout, Entitlements, Link, TrialStarted};
use sofie::prelude::*;
use tracker_contract::area::Team;

use crate::plans::{OPEN_TASKS, PRO};
use crate::queries;
use crate::task::{CreateTask, Task};

pub async fn create_task(
    team: Principal<Team>,
    input: CreateTask,
    read: Read,
    entitlements: Entitlements,
) -> Result<Task> {
    entitlements.allow_another(OPEN_TASKS, queries::open_task_count(&read).await?)?;
    Task::create(input, team.id())
}

pub async fn start_trial(team: Principal<Team>, billing: Billing) -> Result<TrialStarted> {
    billing.start_trial(team.id().into(), PRO).await
}

pub async fn upgrade(team: Principal<Team>, checkout: Checkout) -> Result<Link> {
    checkout
        .subscribe(team.id().into(), PRO, 1, BILLING_PAGE)
        .await
}

pub async fn manage_billing(team: Principal<Team>, checkout: Checkout) -> Result<Link> {
    checkout.portal(team.id().into(), BILLING_PAGE).await
}

const BILLING_PAGE: &str = "/team/billing";
