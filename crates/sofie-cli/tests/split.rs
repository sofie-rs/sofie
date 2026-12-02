use std::fs;

use sofie_cli::{split_module, split_plan};
use sofie_model::testing::{TemporaryDirectory, manifest};

const MODULE: &str = "pub const MODULE: sofie::Module = sofie::Module {\n    name: \"NAME\",\n    \
                      tier: sofie::Tier::Core,\n    context: None,\n    settings: &[],\n    \
                      ..crate::wiring::GENERATED\n};\n";
const CONTRACT: &str = "mod r#gen;\n\npub use r#gen::routes;\n\n";
const LIBRARY: &str = "mod queries;\npub mod module;\nmod wiring;\nmod areas {\n    pub mod web {\n        \
                       pub mod routes;\n    }\n}\n";

fn shop() -> TemporaryDirectory {
    let directory = TemporaryDirectory::new("sofie-split");
    directory.write(
        "Cargo.toml",
        "[workspace]\nresolver = \"3\"\nmembers = [\"app\", \"modules/*\", \"modules/*/contract\"]\n\n\
         [workspace.dependencies]\nsofie = { path = \"sofie\" }\n",
    );
    directory.write(
        "app/Cargo.toml",
        &manifest(
            "shop",
            "sofie.workspace = true\norder = { path = \"../modules/order\" }\n\
             billing = { path = \"../modules/billing\" }\n",
        ),
    );
    directory.write(
        "sofie/Cargo.toml",
        &format!(
            "{}\n[features]\nremote-contracts = []\n",
            manifest("sofie", "")
        ),
    );
    directory.write("sofie/src/lib.rs", "");
    directory.write(
        "app/src/main.rs",
        "mod wiring;\n\nfn main() {\n    let _ = (wiring::MODULES, wiring::app, wiring::worker);\n}\n",
    );
    module(&directory, "billing", "", "/invoices");
    module(
        &directory,
        "order",
        "order-contract = { path = \"contract\" }\nbilling-contract = { path = \"../billing/contract\" }\n",
        "/orders",
    );
    directory.write(
        "modules/order/contract/src/lib.rs",
        &format!(
            "{CONTRACT}{}",
            "#[sofie::contract]\npub trait Orders: Send + Sync {\n    \
         async fn total(&self, order: sofie::db::Uuid) -> sofie::core::Result<i64>;\n}\n\n\
         #[sofie::contract]\npub trait Ledger: Send + Sync {\n    fn now(&self) -> i64;\n}\n\n\
         #[derive(sofie::Event)]\npub struct OrderPlaced {\n    pub order: sofie::db::Uuid,\n}\n"
        ),
    );
    directory
}

fn module(directory: &TemporaryDirectory, name: &str, dependencies: &str, path: &str) {
    directory.write(
        &format!("modules/{name}/Cargo.toml"),
        &manifest(name, dependencies),
    );
    directory.write(
        &format!("modules/{name}/contract/Cargo.toml"),
        &manifest(&format!("{name}-contract"), ""),
    );
    directory.write(&format!("modules/{name}/contract/src/lib.rs"), CONTRACT);
    directory.write(&format!("modules/{name}/src/lib.rs"), LIBRARY);
    directory.write(
        &format!("modules/{name}/src/module.rs"),
        &MODULE.replace("NAME", name),
    );
    directory.write(
        &format!("modules/{name}/src/queries.rs"),
        "pub fn list() {}\n\npub fn show() {}\n",
    );
    directory.write(
        &format!("modules/{name}/src/areas/web/routes.rs"),
        &format!(
            "use sofie::prelude::*;\n\npub fn routes(routes: &mut Routes<Web>) {{\n    \
             routes.get(\"{path}\", queries::list);\n    routes.get(\"{path}/{{*rest}}\", queries::show);\n}}\n"
        ),
    );
    directory.write(&format!("modules/{name}/migrations/0001_start.sql"), "");
}

fn read(directory: &TemporaryDirectory, relative: &str) -> String {
    fs::read_to_string(directory.path(relative)).unwrap()
}

#[test]
fn the_plan_names_what_moves_what_is_served_and_where_each_path_goes() {
    let shop = shop();

    let plan = split_plan(shop.root(), "order").unwrap().to_string();

    for expected in [
        "module `order` leaves `shop` for a new app `order-app`",
        "modules/order → split/order/modules/order",
        "contract order_contract::Orders",
        "event order.OrderPlaced",
        "Served back by shop\n  module billing",
        "method Ledger::now: it is not `async`",
        "/orders → order-app\n  anything else → shop",
        "shop: ORDER_REMOTE_BASE_URL",
        "order-app: BILLING_REMOTE_BASE_URL",
    ] {
        assert!(plan.contains(expected), "{expected}\n\n{plan}");
    }
    assert!(shop.path("modules/order").is_dir(), "a plan writes nothing");
}

#[test]
fn the_plan_names_the_app_s_tests_that_reach_into_the_moved_crate() {
    let shop = shop();
    shop.write(
        "app/tests/orders.rs",
        "use order::Order;\n\n#[test]\nfn placed() {\n    let _ = std::any::type_name::<Order>();\n}\n",
    );
    shop.write(
        "app/tests/support/mod.rs",
        "pub fn order() -> i64 {\n    1\n}\n",
    );

    let plan = split_plan(shop.root(), "order").unwrap();

    let orders = fs::canonicalize(shop.path("app/tests/orders.rs")).unwrap();
    assert_eq!(plan.orphaned_tests, [orders]);
    let shown = plan.to_string();
    assert!(
        shown.contains(
            "Tests naming `order`, which shop no longer depends on: move them to order-app \
             or reach the module through `order-contract`\n  test app/tests/orders.rs\n"
        ),
        "{shown}"
    );
}

#[test]
fn a_module_needing_sofie_identity_is_refused_and_the_plan_says_why() {
    let shop = shop();
    shop.write("sofie-identity/Cargo.toml", &manifest("sofie-identity", ""));
    shop.write("sofie-identity/src/lib.rs", "");
    module(
        &shop,
        "billing",
        "sofie-identity = { path = \"../../sofie-identity\" }\n",
        "/invoices",
    );

    let plan = split_plan(shop.root(), "billing").unwrap();
    let refused = split_module(shop.root(), "billing")
        .err()
        .unwrap()
        .to_string();

    assert_eq!(plan.needs_identity, ["depends on sofie-identity"]);
    assert!(
        plan.to_string()
            .contains("Refused: a split app cannot reach sofie-identity yet, and `billing` needs it\n  needs depends on sofie-identity\n"),
        "{plan}"
    );
    assert!(
        refused.contains("`billing` needs sofie-identity"),
        "{refused}"
    );
    assert!(
        shop.path("modules/billing").is_dir(),
        "a refused split moves nothing"
    );
    assert_eq!(
        split_plan(shop.root(), "order").unwrap().needs_identity,
        Vec::<String>::new()
    );
}

#[test]
fn a_module_whose_contract_signs_organizations_in_is_refused() {
    let shop = shop();
    shop.write("sofie-tenancy/Cargo.toml", &manifest("sofie-tenancy", ""));
    shop.write("sofie-tenancy/src/lib.rs", "");
    shop.write(
        "modules/billing/contract/Cargo.toml",
        &manifest(
            "billing-contract",
            "sofie-tenancy = { path = \"../../../sofie-tenancy\" }\n",
        ),
    );
    shop.write(
        "modules/billing/contract/src/lib.rs",
        &format!(
            "{CONTRACT}pub struct Team;\n\nimpl Area for Team {{\n    const NAME: &'static str = \
             \"team\";\n    const PREFIX: &'static str = \"/team\";\n    type Principal = \
             sofie_tenancy::Organization;\n}}\n\nuse sofie_tenancy::Organization as Org;\n\n\
             pub struct Club;\n\nimpl Area for Club {{\n    const NAME: &'static str = \"club\";\n    \
             const PREFIX: &'static str = \"/club\";\n    type Principal = Org;\n}}\n\n\
             pub struct Organization;\npub struct Local;\n\nimpl Area for Local {{\n    const NAME: \
             &'static str = \"local\";\n    const PREFIX: &'static str = \"/local\";\n    type \
             Principal = Organization;\n}}\n\npub struct Guild;\n\nimpl Area for Guild {{\n    \
             const NAME: &'static str = \"guild\";\n    const PREFIX: &'static str = \"/guild\";\n    \
             type Principal = shared_types::Organization;\n}}\n"
        ),
    );

    let plan = split_plan(shop.root(), "billing").unwrap();

    assert_eq!(
        plan.needs_identity,
        [
            "its contract depends on sofie-tenancy",
            "area `club` signs organizations in through sofie-tenancy",
            "area `guild` signs organizations in through sofie-tenancy",
            "area `team` signs organizations in through sofie-tenancy"
        ]
    );
    assert!(split_module(shop.root(), "billing").is_err());
}

#[test]
fn write_moves_the_module_and_wires_both_apps_to_each_other() {
    let shop = shop();

    let split = split_module(shop.root(), "order").unwrap();

    assert!(!shop.path("modules/order").exists());
    assert!(
        shop.path("split/order/modules/order/migrations/0001_start.sql")
            .is_file()
    );
    let moved = read(&shop, "split/order/modules/order/Cargo.toml");
    assert!(
        moved.contains("billing-contract = { path = \"../../../../modules/billing/contract\" }"),
        "{moved}"
    );
    assert!(
        moved.contains("order-contract = { path = \"contract\" }"),
        "{moved}"
    );
    let left = read(&shop, "app/Cargo.toml");
    assert!(!left.contains("order = {"), "{left}");
    assert!(
        left.contains("order-contract = { path = \"../split/order/modules/order/contract\" }"),
        "{left}"
    );
    assert!(
        left.contains("remote = [\"order\"]") && left.contains("serves = [\"billing\"]"),
        "{left}"
    );
    assert!(left.contains("features = [\"remote-contracts\"]"), "{left}");
    let workspace = read(&shop, "Cargo.toml");
    assert!(
        workspace.contains("\"split/order/app\", \"split/order/modules/*\""),
        "{workspace}"
    );
    assert_eq!(
        read(&shop, "proxy.toml")
            .lines()
            .skip(3)
            .collect::<Vec<_>>(),
        [
            "default = \"shop\"",
            "",
            "[prefixes]",
            "\"/orders\" = \"order-app\""
        ]
    );
    let served = read(&shop, "split/order/app/src/wiring.rs");
    assert!(
        served.contains(".contract::<dyn order_contract::Orders>()"),
        "{served}"
    );
    assert!(!served.contains("Ledger"), "{served}");
    assert!(
        served.contains(".publish(\"order.OrderPlaced\")"),
        "{served}"
    );
    assert!(
        served.contains("sofie::remote::connect(\"billing\")?;"),
        "{served}"
    );
    let left_wiring = read(&shop, "app/src/wiring.rs");
    assert!(
        left_wiring.contains("sofie::remote::connect(\"order\")?;"),
        "{left_wiring}"
    );
    assert!(
        left_wiring.contains(".pull(sofie::remote::feed(\"order\"))"),
        "{left_wiring}"
    );
    assert!(
        !left_wiring.contains("order::module::MODULE"),
        "{left_wiring}"
    );
    assert_ne!(split.generated, []);
}

#[test]
fn splitting_the_last_module_takes_its_members_out_and_earlier_splits_follow_its_contract() {
    let shop = shop();
    split_module(shop.root(), "order").unwrap();

    split_module(shop.root(), "billing").unwrap();

    let workspace = read(&shop, "Cargo.toml");
    assert!(
        !workspace.contains("\"modules/*\"") && !workspace.contains("\"modules/*/contract\""),
        "{workspace}"
    );
    assert!(
        workspace.contains("\"split/billing/modules/*\""),
        "{workspace}"
    );
    let earlier = read(&shop, "split/order/app/Cargo.toml");
    assert!(
        earlier
            .contains("billing-contract = { path = \"../../billing/modules/billing/contract\" }"),
        "{earlier}"
    );
}

#[cfg(feature = "slow-tests")]
mod shop {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use sofie_cli::{new_module, split_module};
    use sofie_model::testing::TemporaryDirectory;

    fn copy_tree(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            if ["target", "node_modules"]
                .iter()
                .any(|skipped| entry.file_name() == *skipped)
            {
                continue;
            }
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_tree(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    /// The copy names the framework's crates by absolute path, so Cargo reuses their builds in the shared target directory.
    fn shop_copy(directory: &TemporaryDirectory) -> PathBuf {
        let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap();
        let workspace = fs::read_to_string(repository.join("Cargo.toml")).unwrap();
        let members_start = workspace.find("members = [").unwrap();
        let members_end =
            workspace.find("exclude = [\"bench\"]\n").unwrap() + "exclude = [\"bench\"]\n".len();
        let workspace = format!(
            "{}members = [\"shop/app\", \"shop/modules/*\", \"shop/modules/*/contract\"]\n{}",
            &workspace[..members_start],
            &workspace[members_end..]
        )
        .replace(
            "path = \"crates/",
            &format!("path = \"{}/crates/", repository.display()),
        );
        directory.write("Cargo.toml", &workspace);
        fs::copy(repository.join("Cargo.lock"), directory.path("Cargo.lock")).unwrap();
        let shop = directory.path("shop");
        copy_tree(&repository.join("examples/shop"), &shop);
        shop
    }

    fn shared_target() -> PathBuf {
        std::env::current_exe()
            .unwrap()
            .ancestors()
            .nth(3)
            .unwrap()
            .to_path_buf()
    }

    /// A new module, as `order` signs members in through sofie-identity, which a split app
    /// does not take yet.
    #[test]
    fn both_apps_of_a_split_shop_compile() {
        let directory = TemporaryDirectory::new("sofie-split-shop");
        let shop = shop_copy(&directory);
        new_module(&shop, "billing").unwrap();

        let split = split_module(&shop, "billing").unwrap();
        let cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .args([
                "check",
                "--offline",
                "--quiet",
                "--workspace",
                "--target-dir",
            ])
            .arg(shared_target())
            .current_dir(directory.root())
            .output()
            .unwrap();

        assert!(split.plan.to.join("app/Cargo.toml").is_file());
        assert!(
            cargo.status.success(),
            "{}",
            String::from_utf8_lossy(&cargo.stderr)
        );
    }
}
