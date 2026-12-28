use sofie::prelude::*;
use tracker_contract::area::Team;

use crate::module::REOPENING;
use crate::{actions, queries, task};

pub fn routes(routes: &mut Routes<Team>) {
    routes
        .screen("/tasks", "tasks", queries::list_tasks)
        .live("tasks");
    routes.post("/tasks", actions::create_task);
    routes.post("/tasks/{task}/complete", task::complete_task);
    routes
        .post("/tasks/{task}/reopen", task::reopen_task)
        .feature(REOPENING);
    routes.screen("/billing", "billing", queries::billing_overview);
    routes.post("/billing/trial", actions::start_trial);
    routes
        .post("/billing/upgrade", actions::upgrade)
        .then_follow();
    routes
        .post("/billing/portal", actions::manage_billing)
        .then_follow();
}
