use sofie_db::{Db, Driver, Step};
use sofie_postgres::Postgres;
use sofie_testing::TestDatabase;

/// Statistics of the empty queue, then more messages than they tell of.
const BURST: &str = "ALTER TABLE sofie.messages SET (autovacuum_enabled = off);
ANALYZE sofie.messages;
INSERT INTO sofie.messages (id, kind, name, payload, available_at)
SELECT gen_random_uuid(), 'job', 'shop.restock', '{}', now() - n * interval '1 millisecond'
FROM generate_series(1, 5000) AS n;";

/// Counts within the claiming transaction, which no other test's work reaches.
const CLAIM_ONE: &str = "DO $$
DECLARE
    claimed integer;
    rows_read bigint;
BEGIN
    SELECT count(*) INTO claimed FROM sofie.claim_messages(
        300000, now(), 1, '{\"job\": [\"shop.restock\"]}', now() - interval '1 hour'
    );
    SELECT seq_tup_read + idx_tup_fetch INTO rows_read
    FROM pg_stat_xact_user_tables WHERE relid = 'sofie.messages'::regclass;
    IF claimed <> 1 OR rows_read > 100 THEN
        RAISE EXCEPTION 'claimed % reading % rows', claimed, rows_read;
    END IF;
END
$$";

#[tokio::test]
async fn claiming_one_message_of_a_burst_does_not_read_them_all() {
    let database = TestDatabase::create().await;
    let db = Db::new(Postgres::connect(database.url()).unwrap());
    db.schema().migrate(&[]).await.unwrap();
    let raw = Postgres::connect(database.url()).unwrap();
    raw.transaction(vec![Step::Script(BURST.to_owned())])
        .await
        .unwrap();

    let claimed = raw
        .transaction(vec![Step::Script(CLAIM_ONE.to_owned())])
        .await;

    claimed.unwrap();
}
