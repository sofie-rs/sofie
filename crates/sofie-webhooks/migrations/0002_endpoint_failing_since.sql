-- When an endpoint first failed since it last worked, so an idle one is not turned off early.
ALTER TABLE webhook_endpoint ADD COLUMN failing_since timestamptz;
