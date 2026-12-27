<img src="https://raw.githubusercontent.com/sofie-rs/sofie/main/.github/assets/logo.svg" alt="Sofie logo" width="72" height="72">

# Sofie

[![crates.io](https://img.shields.io/crates/v/sofie-framework.svg?color=1f7a7a)](https://crates.io/crates/sofie-framework)
[![CI](https://github.com/sofie-rs/sofie/actions/workflows/ci.yml/badge.svg)](https://github.com/sofie-rs/sofie/actions/workflows/ci.yml)

Sofie is a full-stack web framework for Rust. You write records, actions,
queries and HTML templates in a fixed folder structure. Sofie reads that
structure and derives the routing, forms, validation, JSON API, permissions,
telemetry and documentation from it.

[Documentation](https://sofie.rs) · [Getting started](https://sofie.rs/start/getting-started/) · [Tutorial](https://sofie.rs/start/first-page/) · [Examples](examples) · [Benchmarks](bench/results.md)

| | At a glance |
|---|---|
| **Use it for** | Server-rendered web apps, SaaS products and internal tools with a JSON API at the same URLs |
| **Interface** | HTML templates updated over htmx; Svelte where a screen needs it |
| **Database** | Postgres or SQLite. It also holds the event outbox, jobs, schedules and cache |
| **Output** | One binary or container image that runs as web, worker or both |
| **Requires** | Rust 1.99 or later. Node only for Svelte |
| **Status** | Pre-1.0: every planned feature is built, APIs still change between minor versions, and no production app runs on it yet |

## Quick start

```sh
cargo install sofie-cli
sofie new app shop
cd shop
cp .env.example .env
```

Set two values in `.env`:

- `DATABASE_URL`: for a local Postgres, run `docker compose up -d` in this
  repository and use `postgres://sofie:sofie@127.0.0.1:25432/sofie`.
- `SOFIE_SIGNING_KEYS`: the output of `openssl rand -base64 32`.

Then start it:

```sh
sofie dev
```

The app runs at `http://127.0.0.1:8080` and reloads when the code changes. It
has no pages yet; the [tutorial](https://sofie.rs/start/first-page/) adds the
one below in about ten minutes.

## Example

The code you write for a page that lists products and adds new ones. The
table's migration is generated.

```rust
// modules/catalog/src/product/mod.rs
#[derive(Aggregate)]
pub struct Product {
    meta: Meta,
    name: String,
    price: Money,
}

impl Product {
    pub fn new(name: String, price: Money) -> Result<Self> {
        if !price.is_positive() {
            return Err(Error::invalid("price", "must be positive"));
        }
        Ok(Self { meta: Meta::new()?, name, price })
    }
}

// modules/catalog/src/actions.rs
#[derive(Input)]
pub struct AddProduct {
    name: String,
    price: Money,
}

pub async fn add_product(input: AddProduct) -> Result<Product> {
    Product::new(input.name, input.price)
}

// modules/catalog/src/queries.rs
#[derive(ReadModel)]
#[read(from = Product)]
pub struct ProductRow {
    name: String,
    price: Money,
}

pub async fn list_products(read: Read) -> Result<Vec<ProductRow>> {
    ProductRow::query().latest().limit(50).all(&read).await
}

// modules/catalog/src/areas/web/routes.rs
pub fn routes(routes: &mut Routes<Web>) {
    routes.screen("/products", "products", queries::list_products);
    routes
        .post("/products", actions::add_product)
        .then_screen("products", "products");
}
```

```html
<!-- modules/catalog/src/areas/web/screens/products.html -->
<Section title="Products">
  <Form id="add-product" post="/products" target="products">
    <Submit label="Add product" />
  </Form>
  <Table id="products" of={data} columns="name price" />
</Section>
```

It produces this page (illustration):

<img src="https://raw.githubusercontent.com/sofie-rs/sofie/main/.github/assets/products-page.svg" alt="The products page: a form with name and price fields, the message 'must be positive' under a price of 0, an Add product button, and a table of products with prices" width="720">

| Behavior | Where it comes from |
|---|---|
| Form fields, labels and the money input | The `AddProduct` struct |
| `422` with the message under the field | The error `Product::new` returns |
| JSON at the same URL with `Accept: application/json` | The `list_products` query |
| The table updates without a page reload | `target="products"` on the form |
| The product is saved in one transaction | The value `add_product` returns |
| `403` for a post from another site | On for every unsafe request |

## How it works

Where a file is says what it is, so nothing is registered by hand:

```text
shop/
├── app/                      the binary; its wiring is generated
└── modules/
    └── catalog/
        ├── contract/         what other modules may use
        ├── migrations/       SQL, checked against the records
        └── src/
            ├── product/      a record and its rules
            ├── actions.rs    writes
            ├── queries.rs    reads, on a read-only connection
            ├── listeners.rs  reactions to events
            ├── jobs.rs       background and scheduled work
            └── areas/web/    routes and screens for one audience
```

`sofie gen` writes the wiring as plain Rust that you commit and can read.
`sofie check` runs inside `cargo build` and fails it when, for example, a module
reaches into another or a template uses a field its query does not return:

```text
error[screen-binding]: `data[…].stock` at column 29 cannot be filled from the data of loader
`queries::list_products`: read model `ProductRow` has no field `stock`; its fields are name,
price, so it would render empty
  --> modules/catalog/src/areas/web/screens/products.html:6
   = help: bind a field the read model declares, or add the field to it
```

What this costs you: the folder layout is not yours to choose, and an exception
to a check needs an explicit entry with its reason.
[Why Sofie](https://sofie.rs/why/philosophy/) covers the trade-offs.

## Features

| Area | Included |
|---|---|
| [Screens](https://sofie.rs/architecture/screens/) | Server-rendered templates, htmx updates, Svelte islands with typed props |
| Data | Typed queries, migration checks for zero-downtime deploys, soft delete, slugs, audit |
| Messages | Transactional outbox, listeners, retried jobs, schedules |
| Accounts | Sign-up, password reset, passkeys, OAuth, TOTP, revocable sessions, impersonation, organizations and seats |
| [Security](https://sofie.rs/features/security/) | CSRF protection, sealed cookies, rate limits, owner scoping, permissions, an allowlist for outgoing requests |
| [Billing](https://sofie.rs/features/billing/) | Stripe and Paddle |
| [Mail and notifications](https://sofie.rs/features/mail-and-notifications/), [feature flags](https://sofie.rs/features/feature-flags/), [content pages](https://sofie.rs/features/content/) | Optional packages |
| [Data services](https://sofie.rs/features/data-services/) | Search, file storage and cache, with Meilisearch, S3 and Redis as options |
| [Observability](https://sofie.rs/features/observability/) | Traces, logs, metrics, product events and health checks, with personal data masked |
| [Testing](https://sofie.rs/features/testing/) | Test harness with a movable clock, fixtures, fuzzing, load tests, seed data |
| [Generated docs](https://sofie.rs/features/generated-docs/) | Architecture, flow, security and telemetry pages, OpenAPI, TypeScript types |

## Benchmarks

The same shop, accounts included, built in Sofie and in
[Loco](https://loco.rs), another full-stack Rust framework:

| | Sofie | Loco |
|---|---:|---:|
| JSON list, requests per second | 24,313 | 5,894 |
| HTML page, requests per second | 23,804 | 5,632 |
| Form post, requests per second | 9,994 | 4,173 |
| Memory after the runs | 19 MB | 34 MB |
| Clean release build | 20.4 s | 80.8 s |
| Release binary | 9.4 MB | 32.6 MB |
| App code, without tests | 365 lines | 1,834 lines |

Apple M3 Pro, 2026-10-16, with the load generator and Postgres on the same
machine, so read the numbers as a comparison between the two.
[Methodology and caveats](https://sofie.rs/why/performance/) ·
[Raw results](bench/results.md)

## Coding agents

Every app has an `AGENTS.md`, kept current by `sofie gen`, that says what goes
where and lists every command. Agents and people can also ask the app directly:

| Command | Answers |
|---|---|
| `sofie routes` | Every endpoint |
| `sofie explain catalog.web.add_product` | One endpoint: its input, an example body, the call flow and the screen it renders |
| `sofie check` | What breaks the structure, where, and how to fix it |
| [`sofie mcp`](https://sofie.rs/features/ai-agents/) | The same app model over the Model Context Protocol |

## Repository

| Path | Contents |
|---|---|
| [`crates/sofie`](crates/sofie) | The crate an app depends on: package `sofie-framework`, library `sofie` |
| [`crates/sofie-cli`](crates/sofie-cli) | The `sofie` command |
| [`examples/shop`](examples/shop) | The benchmarked shop: accounts, orders, events, a listener and an hourly job |
| [`examples/saas`](examples/saas) | A team task tracker: subscriptions, roles, a live board, impersonation, outgoing webhooks |
| [`examples/islands`](examples/islands), [`examples/clients`](examples/clients) | Svelte islands, and screens compiled into a Svelte client area |
| [`docs/structure.md`](docs/structure.md), [`docs/core.md`](docs/core.md) | The structure every app follows, and how the framework implements it |
| [`bench`](bench) | The benchmarks and the Loco version of the shop |

## Road to 1.0

1.0 is a promise that the public API holds until 2.0. Before making it:

- [ ] A full audit round finds nothing of medium or high severity.
- [ ] The whole suite passes with every feature on, not only feature by feature.
- [ ] A real product, not only the example shop, is built on Sofie and the API
      changes it asks for are made.
- [ ] The public surface of `sofie-framework` and `sofie-cli` is reviewed and
      frozen.

## Contributing

```sh
docker compose up -d
cargo run -p sofie-cli --bin sofie -- check examples/shop
cargo test --workspace
```

`docker compose up -d` starts the development and test Postgres on port 25432.
Each test creates and drops its own database there; set
`SOFIE_TEST_DATABASE_URL` to use another server.

Before a change lands:

```sh
cargo fmt --all
cargo clippy --workspace --all-targets --all-features
cargo test -p sofie-check --test structure
cargo test --workspace --all-features
```

The structure test holds the comment-density, god-type and dead-code ceilings
that `sofie check` applies to apps. Tests that build and run the shop sit
behind the `slow-tests` feature of `sofie-check` and `sofie-cli`, which
`--all-features` turns on.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in this work by you, as defined in the Apache-2.0 license, shall
be dual licensed as above, without any additional terms or conditions.
