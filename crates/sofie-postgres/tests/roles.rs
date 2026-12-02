#![cfg(feature = "module-roles")]

use sofie_core::{ColumnReader, Result, SqlValue};
use sofie_db::{Aggregate, Db, Field, File, Meta, Migrations};
use sofie_postgres::Postgres;
use sofie_testing::TestDatabase;

const MODULE_ROLE: &str = include_str!("../../sofie-cli/module_role.sql");

const ITEMS: File = File::new(
    "0001_items.sql",
    b"CREATE TABLE items (id uuid PRIMARY KEY, version int8 NOT NULL);
     INSERT INTO items VALUES (gen_random_uuid(), 1);",
);

/// Role migration first, table in a later one, as in an app that had tables before roles.
fn module(name: &'static str) -> Migrations {
    let role = MODULE_ROLE.replace("{module}", name);
    Migrations::new(
        name,
        Vec::leak(vec![
            File::new("0000_module_role.sql", String::leak(role).as_bytes()),
            ITEMS,
        ]),
    )
}

fn module_without_role(name: &'static str) -> Migrations {
    Migrations::new(name, Vec::leak(vec![ITEMS]))
}

/// Stamps each row with the role that inserted it.
const WRITER: File = File::new(
    "0002_writer.sql",
    b"ALTER TABLE items ADD COLUMN written_by text;
     CREATE FUNCTION stamp_writer() RETURNS trigger LANGUAGE plpgsql AS $$
     BEGIN NEW.written_by := current_user; RETURN NEW; END $$;
     CREATE TRIGGER stamp_writer BEFORE INSERT ON items
         FOR EACH ROW EXECUTE FUNCTION stamp_writer();",
);

fn module_with_writer(name: &'static str) -> Migrations {
    let role = MODULE_ROLE.replace("{module}", name);
    Migrations::new(
        name,
        Vec::leak(vec![
            File::new("0000_module_role.sql", String::leak(role).as_bytes()),
            ITEMS,
            WRITER,
        ]),
    )
}

trait Module: Send + Sync + 'static {
    const NAME: &'static str;
}

struct Alpha;

impl Module for Alpha {
    const NAME: &'static str = "roles_alpha";
}

struct Beta;

impl Module for Beta {
    const NAME: &'static str = "roles_beta";
}

struct Gamma;

impl Module for Gamma {
    const NAME: &'static str = "roles_gamma";
}

struct Item<M = Alpha> {
    meta: Meta,
    module: std::marker::PhantomData<M>,
}

impl<M: Module> Item<M> {
    fn new() -> Self {
        Self {
            meta: Meta::new().unwrap(),
            module: std::marker::PhantomData,
        }
    }
}

impl<M: Module> Aggregate for Item<M> {
    const NAME: &'static str = "items";
    const MODULE: &'static str = M::NAME;
    const FIELDS: &'static [Field] = &[];

    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn meta_mut(&mut self) -> &mut Meta {
        &mut self.meta
    }

    fn encode(&self, _: &mut Vec<SqlValue>) {}

    fn decode(meta: Meta, _: &mut dyn ColumnReader) -> Result<Self> {
        Ok(Self {
            meta,
            module: std::marker::PhantomData,
        })
    }
}

#[tokio::test]
async fn raw_sql_runs_as_its_module_s_role_which_reaches_no_other_module() {
    let database = TestDatabase::create().await;
    let db = Db::new(Postgres::connect(database.url()).unwrap());
    db.schema()
        .migrate(&[module("roles_alpha"), module("roles_beta")])
        .await
        .unwrap();

    assert_roles_hold(&db, &database).await;
}

/// The migrator applies every file it has no record of, whatever its number.
#[tokio::test]
async fn a_role_migration_added_after_the_tables_were_migrated_is_applied() {
    let database = TestDatabase::create().await;
    let db = Db::new(Postgres::connect(database.url()).unwrap());
    db.schema()
        .migrate(&[
            module_without_role("roles_alpha"),
            module_without_role("roles_beta"),
        ])
        .await
        .unwrap();

    db.schema()
        .migrate(&[module("roles_alpha"), module("roles_beta")])
        .await
        .unwrap();

    assert_roles_hold(&db, &database).await;
}

#[tokio::test]
async fn a_commit_writes_each_module_s_records_as_that_module_s_role() {
    let database = TestDatabase::create().await;
    let db = Db::new(Postgres::connect(database.url()).unwrap());
    db.schema()
        .migrate(&[
            module_with_writer("roles_alpha"),
            module_with_writer("roles_beta"),
        ])
        .await
        .unwrap();
    let mut both = (Item::<Alpha>::new(), Item::<Beta>::new());

    db.commit(&mut both).await.unwrap();

    let writers = sofie_db::query_values(
        &Postgres::connect(database.url()).unwrap(),
        "SELECT written_by FROM roles_alpha.items WHERE written_by IS NOT NULL
         UNION ALL
         SELECT written_by FROM roles_beta.items WHERE written_by IS NOT NULL",
        &[],
    )
    .await
    .unwrap();
    let roles = sofie_db::query_values(
        &Postgres::connect(database.url()).unwrap(),
        "SELECT sofie.module_role_name('roles_alpha') UNION ALL
         SELECT sofie.module_role_name('roles_beta')",
        &[],
    )
    .await
    .unwrap();
    assert_eq!(writers, roles);
}

/// A raw step on `M`'s items, planned after another module's write.
struct Bumped<M>(std::marker::PhantomData<M>);

impl<M: Module> sofie_db::Outcome for Bumped<M> {
    fn plan(&self, plan: &mut sofie_db::Plan<'_>) -> Result<()> {
        let sql = format!("UPDATE {}.items SET version = version + 1", M::NAME);
        plan.push_as::<Item<M>>(sofie_db::Step::statement(sql, Vec::new(), Some(1)));
        Ok(())
    }
}

#[tokio::test]
async fn a_raw_step_runs_as_its_own_module_after_another_module_s_write() {
    let database = TestDatabase::create().await;
    let db = Db::new(Postgres::connect(database.url()).unwrap());
    db.schema()
        .migrate(&[module("roles_alpha"), module("roles_beta")])
        .await
        .unwrap();

    db.commit(&mut (
        Item::<Alpha>::new(),
        Bumped::<Beta>(std::marker::PhantomData),
    ))
    .await
    .unwrap();
}

/// The module without a role is written as the login, not as the module before it.
#[tokio::test]
async fn a_module_without_its_role_is_written_as_the_login_after_one_with_a_role() {
    let database = TestDatabase::create().await;
    let db = Db::new(Postgres::connect(database.url()).unwrap());
    db.schema()
        .migrate(&[module("roles_alpha"), module_without_role("roles_gamma")])
        .await
        .unwrap();

    db.commit(&mut (Item::<Alpha>::new(), Item::<Gamma>::new()))
        .await
        .unwrap();
}

struct Restocked;

impl serde::Serialize for Restocked {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_unit()
    }
}

impl sofie_db::Input for Restocked {
    fn from_json(_: serde_json::Value) -> Result<Self> {
        Ok(Self)
    }
}

impl sofie_db::Event for Restocked {
    const NAME: &'static str = "roles_alpha.Restocked";
}

/// The event is queued and dropped in the commit; a module role may only queue it.
#[tokio::test]
async fn a_commit_raising_an_event_no_worker_hears_writes_as_its_module_s_role() {
    let database = TestDatabase::create().await;
    let db = Db::new(Postgres::connect(database.url()).unwrap());
    db.schema().migrate(&[module("roles_alpha")]).await.unwrap();
    sofie_db::worker::Worker::new(db.clone())
        .drain()
        .await
        .unwrap();
    let mut item = Item::<Alpha>::new();
    item.meta_mut().raise(Restocked).unwrap();

    db.commit(&mut item).await.unwrap();

    let postgres = Postgres::connect(database.url()).unwrap();
    assert_eq!(
        sofie_db::query_values(
            &postgres,
            "SELECT (SELECT count(*) FROM roles_alpha.items), (SELECT count(*) FROM sofie.messages)",
            &[]
        )
        .await
        .unwrap(),
        vec![vec![SqlValue::Int(2), SqlValue::Int(0)]]
    );
}

#[tokio::test]
async fn a_commit_raising_an_event_a_worker_hears_queues_its_listener_job() {
    let database = TestDatabase::create().await;
    let db = Db::new(Postgres::connect(database.url()).unwrap());
    db.schema().migrate(&[module("roles_alpha")]).await.unwrap();
    sofie_db::worker::publish_heard(
        &sofie_db::worker::Worker::new(db.clone())
            .on::<Restocked, _>("roles_alpha.restock", restock),
    );
    let mut item = Item::<Alpha>::new();
    item.meta_mut().raise(Restocked).unwrap();

    db.commit(&mut item).await.unwrap();

    let postgres = Postgres::connect(database.url()).unwrap();
    assert_eq!(
        sofie_db::query_values(&postgres, "SELECT kind, name FROM sofie.messages", &[])
            .await
            .unwrap(),
        vec![vec![
            SqlValue::Text("job".to_owned()),
            SqlValue::Text("roles_alpha.restock".to_owned())
        ]]
    );
}

async fn restock() -> Result<()> {
    Ok(())
}

#[tokio::test]
async fn a_module_role_remembers_the_records_its_mirrors_drop() {
    let database = TestDatabase::create().await;
    let db = Db::new(Postgres::connect(database.url()).unwrap());
    db.schema().migrate(&[module("roles_gamma")]).await.unwrap();

    let granted = sofie_db::query_values(
        &Postgres::connect(database.url()).unwrap(),
        "SELECT has_table_privilege(sofie.module_role_name('roles_gamma'), \
         'sofie.mirror_forgotten', 'INSERT, UPDATE')",
        &[],
    )
    .await
    .unwrap();

    assert_eq!(granted, vec![vec![SqlValue::Bool(true)]]);
}

/// Roles belong to the whole server, so another database's module of the same name has one.
#[tokio::test]
async fn a_role_this_database_never_set_up_is_not_entered() {
    let elsewhere = TestDatabase::create().await;
    Db::new(Postgres::connect(elsewhere.url()).unwrap())
        .schema()
        .migrate(&[module("roles_gamma")])
        .await
        .unwrap();
    let database = TestDatabase::create().await;
    let db = Db::new(Postgres::connect(database.url()).unwrap());
    db.schema()
        .migrate(&[module_without_role("roles_gamma")])
        .await
        .unwrap();

    db.commit(&mut Item::<Gamma>::new()).await.unwrap();
    let read = db
        .read()
        .sql::<Item<Gamma>>("SELECT id, version FROM roles_gamma.items")
        .all()
        .await
        .unwrap();

    assert_eq!(read.len(), 2);
    let postgres = Postgres::connect(database.url()).unwrap();
    assert_eq!(
        sofie_db::query_values(&postgres, "SELECT count(*) FROM roles_gamma.items", &[])
            .await
            .unwrap(),
        vec![vec![SqlValue::Int(2)]]
    );
}

async fn assert_roles_hold(db: &Db, database: &TestDatabase) {
    let read = db.read();

    let own = read
        .sql::<Item>("SELECT id, version FROM roles_alpha.items")
        .all()
        .await
        .unwrap();
    let other = read
        .sql::<Item>("SELECT id, version FROM roles_beta.items")
        .all()
        .await
        .err()
        .unwrap();

    assert_eq!(own.len(), 1);
    assert!(
        format!("{other:?}").contains("permission denied for schema roles_beta"),
        "{other:?}"
    );
    let postgres = Postgres::connect(database.url()).unwrap();
    assert_eq!(
        sofie_db::query_values(&postgres, "SELECT count(*) FROM roles_beta.items", &[])
            .await
            .unwrap(),
        vec![vec![SqlValue::Int(1)]],
        "the app's own login reads every module"
    );
}

/// The move of legacy roles as 0029 repeats it, with schema names compared as Postgres quotes them.
const MOVING_ROLES: &str = include_str!("../migrations/0029_legacy_roles_of_keyword_modules.sql");

async fn schema_owner(database: &TestDatabase, schema: &str) -> SqlValue {
    let postgres = Postgres::connect(database.url()).unwrap();
    let rows = sofie_db::query_values(
        &postgres,
        "SELECT pg_get_userbyid(nspowner)::text FROM pg_namespace WHERE nspname = $1",
        &[SqlValue::Text(schema.to_owned())],
    )
    .await
    .unwrap();
    rows.into_iter().next().unwrap().remove(0)
}

#[tokio::test]
async fn two_databases_with_a_module_of_the_same_name_get_a_role_each() {
    let first = TestDatabase::create().await;
    let second = TestDatabase::create().await;
    for database in [&first, &second] {
        Db::new(Postgres::connect(database.url()).unwrap())
            .schema()
            .migrate(&[module("roles_alpha")])
            .await
            .unwrap();
    }

    let first_owner = schema_owner(&first, "roles_alpha").await;
    let second_owner = schema_owner(&second, "roles_alpha").await;

    assert_ne!(first_owner, second_owner);
    assert_ne!(first_owner, SqlValue::Text("roles_alpha".to_owned()));
}

struct Delta;

impl Module for Delta {
    const NAME: &'static str = "roles_delta";
}

/// The state a database migrated before roles were named after it is in.
const LEGACY: &str = "
    DO $$ BEGIN CREATE ROLE roles_delta NOLOGIN; EXCEPTION WHEN duplicate_object THEN NULL; END $$;
    GRANT roles_delta TO CURRENT_USER;
    CREATE SCHEMA roles_delta AUTHORIZATION roles_delta;
    CREATE TABLE roles_delta.items (id uuid PRIMARY KEY, version int8 NOT NULL);
    ALTER TABLE roles_delta.items OWNER TO roles_delta;
    ALTER DEFAULT PRIVILEGES IN SCHEMA roles_delta GRANT ALL ON TABLES TO roles_delta;
    GRANT USAGE ON SCHEMA sofie TO roles_delta;
    GRANT INSERT ON sofie.messages TO roles_delta;
    GRANT SELECT, INSERT ON sofie.history TO roles_delta;
    INSERT INTO sofie.migrations (module, name, checksum)
        VALUES ('roles_delta', '0000_module_role.sql', 'legacy');
";

async fn migrated_client(database: &TestDatabase) -> tokio_postgres::Client {
    Db::new(Postgres::connect(database.url()).unwrap())
        .schema()
        .migrate(&[])
        .await
        .unwrap();
    let (client, connection) = tokio_postgres::connect(database.url(), tokio_postgres::NoTls)
        .await
        .unwrap();
    tokio::spawn(connection);
    client
}

#[tokio::test]
async fn a_role_named_as_its_schema_moves_to_the_database_s_name() {
    let database = TestDatabase::create().await;
    let db = Db::new(Postgres::connect(database.url()).unwrap());
    let client = migrated_client(&database).await;
    client.batch_execute(LEGACY).await.unwrap();

    client.batch_execute(MOVING_ROLES).await.unwrap();

    let renamed = client
        .query_one(
            "SELECT pg_get_userbyid(relowner)::text = sofie.module_role_name('roles_delta'),
                    NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'roles_delta')
             FROM pg_class WHERE oid = 'roles_delta.items'::regclass",
            &[],
        )
        .await
        .unwrap();
    assert!(renamed.get::<_, bool>(0), "the table moved to the new role");
    assert!(renamed.get::<_, bool>(1), "the old role is dropped");
    assert_eq!(
        schema_owner(&database, "roles_delta").await,
        client
            .query_one("SELECT sofie.module_role_name('roles_delta')", &[])
            .await
            .map(|row| SqlValue::Text(row.get(0)))
            .unwrap()
    );
    db.commit(&mut Item::<Delta>::new()).await.unwrap();
}

#[tokio::test]
async fn a_module_named_as_an_sql_keyword_moves_its_role_too() {
    let database = TestDatabase::create().await;
    let client = migrated_client(&database).await;
    client
        .batch_execute(
            &LEGACY
                .replace("roles_delta", "\"analyse\"")
                .replace("'\"analyse\"'", "'analyse'"),
        )
        .await
        .unwrap();

    client.batch_execute(MOVING_ROLES).await.unwrap();

    let moved = client
        .query_one(
            "SELECT pg_get_userbyid(relowner)::text = sofie.module_role_name('analyse')
             FROM pg_class WHERE oid = 'analyse.items'::regclass",
            &[],
        )
        .await
        .unwrap();
    assert!(
        moved.get::<_, bool>(0),
        "the keyword module's table moved to the new role"
    );
}

/// Postgres's own per-user schema, and a schema no module of this app migrated.
const FOREIGN_SCHEMAS: &str = "
    DO $$ BEGIN CREATE ROLE roles_personal LOGIN; EXCEPTION WHEN duplicate_object THEN NULL; END $$;
    DO $$ BEGIN CREATE ROLE roles_foreign NOLOGIN; EXCEPTION WHEN duplicate_object THEN NULL; END $$;
    CREATE SCHEMA AUTHORIZATION roles_personal;
    CREATE SCHEMA AUTHORIZATION roles_foreign;
    INSERT INTO sofie.migrations (module, name, checksum)
        VALUES ('roles_personal', '0000_module_role.sql', 'legacy');
";

#[tokio::test]
async fn a_login_s_own_schema_and_a_schema_of_no_module_keep_their_roles() {
    let database = TestDatabase::create().await;
    let client = migrated_client(&database).await;
    client.batch_execute(FOREIGN_SCHEMAS).await.unwrap();

    client.batch_execute(MOVING_ROLES).await.unwrap();

    for schema in ["roles_personal", "roles_foreign"] {
        assert_eq!(
            schema_owner(&database, schema).await,
            SqlValue::Text(schema.to_owned())
        );
    }
}

/// Group roles an administrator made, each named and owning its schema as a module's
/// role would: one never granted what a commit writes, one owning a table elsewhere.
const GROUP_ROLES: &str = "
    DO $$ BEGIN CREATE ROLE roles_zeta NOLOGIN; EXCEPTION WHEN duplicate_object THEN NULL; END $$;
    DO $$ BEGIN CREATE ROLE roles_eta NOLOGIN; EXCEPTION WHEN duplicate_object THEN NULL; END $$;
    GRANT roles_zeta, roles_eta TO CURRENT_USER;
    CREATE SCHEMA roles_zeta AUTHORIZATION roles_zeta;
    CREATE SCHEMA roles_eta AUTHORIZATION roles_eta;
    CREATE TABLE public.roles_zeta_reports (id int);
    GRANT SELECT ON public.roles_zeta_reports TO roles_zeta;
    CREATE TABLE public.roles_eta_reports (id int);
    ALTER TABLE public.roles_eta_reports OWNER TO roles_eta;
    GRANT INSERT ON sofie.messages TO roles_eta;
    INSERT INTO sofie.migrations (module, name, checksum)
        VALUES ('roles_zeta', '0000_module_role.sql', 'legacy'),
               ('roles_eta', '0000_module_role.sql', 'legacy');
";

#[tokio::test]
async fn a_group_role_an_administrator_made_keeps_what_it_holds() {
    let database = TestDatabase::create().await;
    let client = migrated_client(&database).await;
    client.batch_execute(GROUP_ROLES).await.unwrap();

    client.batch_execute(MOVING_ROLES).await.unwrap();

    for role in ["roles_zeta", "roles_eta"] {
        assert_eq!(
            schema_owner(&database, role).await,
            SqlValue::Text(role.to_owned())
        );
    }
    let kept = client
        .query_one(
            "SELECT has_table_privilege('roles_zeta', 'public.roles_zeta_reports', 'SELECT'),
                    pg_get_userbyid(relowner)::text = 'roles_eta'
             FROM pg_class WHERE oid = 'public.roles_eta_reports'::regclass",
            &[],
        )
        .await
        .unwrap();
    assert!(kept.get::<_, bool>(0), "the grant elsewhere is kept");
    assert!(
        kept.get::<_, bool>(1),
        "the table elsewhere keeps its owner"
    );
}

/// A login that may create roles but holds no admin option on a role another app made.
const SHARED_LEGACY: &str = "
    DO $$ BEGIN CREATE ROLE roles_migrator NOLOGIN CREATEROLE; EXCEPTION WHEN duplicate_object THEN NULL; END $$;
    DO $$ BEGIN CREATE ROLE roles_epsilon NOLOGIN; EXCEPTION WHEN duplicate_object THEN NULL; END $$;
    GRANT roles_epsilon TO roles_migrator;
    DO $$ BEGIN EXECUTE format('GRANT CREATE ON DATABASE %I TO PUBLIC', current_database()); END $$;
    CREATE SCHEMA roles_epsilon AUTHORIZATION roles_epsilon;
    GRANT INSERT ON sofie.messages TO roles_epsilon;
    INSERT INTO sofie.migrations (module, name, checksum)
        VALUES ('roles_epsilon', '0000_module_role.sql', 'legacy');
    ALTER SCHEMA sofie OWNER TO roles_migrator;
    ALTER TABLE sofie.messages OWNER TO roles_migrator;
    ALTER TABLE sofie.history OWNER TO roles_migrator;
    ALTER TABLE sofie.idempotency OWNER TO roles_migrator;
    ALTER TABLE sofie.flags OWNER TO roles_migrator;
    ALTER TABLE sofie.mirror_forgotten OWNER TO roles_migrator;
    ALTER TABLE sofie.previous_slug OWNER TO roles_migrator;
    GRANT SELECT ON sofie.migrations TO roles_migrator;
    SET ROLE roles_migrator;
";

#[tokio::test]
async fn a_legacy_role_this_login_may_not_drop_is_left_behind() {
    let database = TestDatabase::create().await;
    let client = migrated_client(&database).await;
    client.batch_execute(SHARED_LEGACY).await.unwrap();

    client.batch_execute(MOVING_ROLES).await.unwrap();

    let moved = client
        .query_one(
            "SELECT pg_get_userbyid(nspowner)::text = sofie.module_role_name('roles_epsilon'),
                    EXISTS (SELECT FROM pg_roles WHERE rolname = 'roles_epsilon')
             FROM pg_namespace WHERE nspname = 'roles_epsilon'",
            &[],
        )
        .await
        .unwrap();
    assert!(moved.get::<_, bool>(0), "the schema moved to the new role");
    assert!(moved.get::<_, bool>(1), "the old role is left");
}

#[tokio::test]
async fn a_long_module_name_names_the_role_postgres_stores() {
    let module_name = "roles_with_a_module_name_longer_than_a_digest_fits";
    let database = TestDatabase::create().await;
    Db::new(Postgres::connect(database.url()).unwrap())
        .schema()
        .migrate(&[module(module_name)])
        .await
        .unwrap();
    let postgres = Postgres::connect(database.url()).unwrap();

    let named = sofie_db::query_values(
        &postgres,
        "SELECT sofie.module_role_name($1)",
        &[SqlValue::Text(module_name.to_owned())],
    )
    .await
    .unwrap();

    assert_eq!(named[0][0], schema_owner(&database, module_name).await);
}
