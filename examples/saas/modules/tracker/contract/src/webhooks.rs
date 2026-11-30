use sofie::db::Resolve;
use sofie::http::RequestContext;
use sofie::prelude::*;
use sofie_tenancy::Acting;
use sofie_webhooks::{WebhookArea, WebhookEvent};

use crate::area::Team;

pub const TASK_COMPLETED: WebhookEvent =
    WebhookEvent::new("task.completed", "A task of the team was completed.");

impl WebhookArea for Team {
    const WEBHOOK_EVENTS: &'static [WebhookEvent] = &[TASK_COMPLETED];

    async fn managing<M: Send>(context: &mut RequestContext<Self, M>) -> Result<()> {
        Acting::resolve(context).await?.managing()
    }
}
