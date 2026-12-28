use sofie::prelude::*;
use sofie_tenancy::OrganizationId;

use tracker_contract::TaskCompleted;

#[derive(Aggregate)]
pub struct Task {
    meta: Meta,
    #[owner]
    organization: OrganizationId,
    #[length(min = 1, max = 120)]
    title: String,
    #[state]
    status: TaskStatus,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Enum)]
pub enum TaskStatus {
    #[default]
    #[to(Done, action = complete_task, raises = TaskCompleted)]
    Open,
    #[to(Open, action = reopen_task)]
    Done,
}

impl From<&Task> for TaskCompleted {
    fn from(task: &Task) -> Self {
        Self {
            task: task.id().uuid(),
            organization: task.organization.uuid(),
            title: task.title.clone(),
        }
    }
}
