-- Claims in the order of `messages_due`. The planner sizes the queue by its last
-- statistics, which a burst outgrows, and then reads and sorts every waiting
-- message to claim one; with sorting off it walks the index whatever they say.
-- `ARRAY(…)` runs the locking subquery once, where `IN (…)` may run it again and
-- claim past the limit.
CREATE FUNCTION claim_messages(
    lease_milliseconds bigint, due timestamptz, at_most bigint, mine jsonb, held_until timestamptz
) RETURNS SETOF messages
LANGUAGE plpgsql SET enable_sort = off AS $$
BEGIN
    RETURN QUERY UPDATE sofie.messages AS claimed
    SET claimed_until = now() + lease_milliseconds * interval '1 millisecond',
        attempts = claimed.attempts + 1
    WHERE claimed.id = ANY(ARRAY(
        SELECT waiting.id FROM sofie.messages AS waiting
        WHERE waiting.dead_at IS NULL
            AND waiting.available_at <= due
            AND (waiting.claimed_until IS NULL OR waiting.claimed_until <= now())
            AND ((mine -> waiting.kind) ? waiting.name OR waiting.available_at <= held_until)
        ORDER BY waiting.available_at
        LIMIT at_most
        FOR UPDATE SKIP LOCKED
    ))
    RETURNING claimed.*;
END
$$;
