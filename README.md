<p align="center">
  <img src="https://raw.githubusercontent.com/sofie-rs/sofie/main/.github/assets/banner.svg" alt="Sofie: the full-stack Rust web framework that reads your whole app and writes the rest" width="100%">
</p>

<p align="center">
  <a href="https://crates.io/crates/sofie-framework"><img src="https://img.shields.io/crates/v/sofie-framework.svg?color=1f7a7a" alt="crates.io"></a>
  <a href="https://sofie.rs"><img src="https://img.shields.io/badge/docs-sofie.rs-1f7a7a" alt="docs"></a>
  <a href="https://github.com/sofie-rs/sofie/actions/workflows/ci.yml"><img src="https://github.com/sofie-rs/sofie/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <img src="https://img.shields.io/badge/rust-1.99%2B-1f7a7a" alt="Rust 1.99+">
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue" alt="license"></a>
</p>

<p align="center">
  <a href="https://sofie.rs/start/getting-started/"><b>Get started</b></a> ·
  <a href="https://sofie.rs/start/first-page/"><b>Your first page</b></a> ·
  <a href="https://sofie.rs/architecture/overview/"><b>Architecture</b></a> ·
  <a href="examples/shop"><b>Example shop</b></a> ·
  <a href="bench/results.md"><b>Benchmarks</b></a>
</p>

Sofie is a full-stack web framework for Rust. Every app has the same fixed
structure, so the framework knows where each route, record, screen and listener
lives. From that it derives the wiring, endpoints, forms, permissions,
telemetry, documentation and architecture checks you would otherwise write and
keep in step by hand. **You write the business
logic; the compiler and `sofie check` keep the rest honest.**

- **Little code.** No request parsing, form fields or route registration to
  write: the example shop is a fifth the size of its [Loco](https://loco.rs) twin.
- **Architecture that cannot drift.** A module reaching into another, a stale
  wiring file or an unsafe migration fails `cargo build`, not a code review.
- **Production defaults.** CSRF, sealed sessions, owner scoping, an
  outgoing-request allowlist, masked logs, traces, metrics and health checks,
  with no configuration.
- **One database.** Postgres (or SQLite) also carries the event outbox, jobs,
  schedules and cache. Redis and Meilisearch are optional.

> [!WARNING]
> **Pre-1.0.** Every planned feature is built and has been through sixteen
> audit rounds, but APIs still change between minor versions and no
> production app runs on Sofie yet. Try it, but wait for 1.0 before building
> production on it; see [Road to 1.0](#road-to-10).

## Quick start

Requires Rust 1.99 and Postgres.

```sh
cargo install sofie-cli
sofie new app shop
cd shop
cp .env.example .env    # set DATABASE_URL and SOFIE_SIGNING_KEYS
sofie dev
```

`SOFIE_SIGNING_KEYS` takes the output of `openssl rand -base64 32`. For a local
database, `docker compose up -d` in this repository starts one at
`postgres://sofie:sofie@127.0.0.1:25432/sofie`.

Then follow [Your first page](https://sofie.rs/start/first-page/) to build the
catalog below, step by step, in about ten minutes.

## What you write, what you get

A product catalog takes five short files: a record, an action, a query, the
routes and a screen.

<p align="center">
  <img src="https://raw.githubusercontent.com/sofie-rs/sofie/main/.github/assets/showcase.svg" alt="An action and a short template on the left; on the right, an illustration of the page derived from them: a form with a validation message under the price, and a product table" width="100%">
</p>

<details>
<summary><b>Show all five files</b></summary>

**The record** and the rule it enforces · `modules/catalog/src/product/mod.rs`

```rust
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
```

**An action** that adds one · `modules/catalog/src/actions.rs`

```rust
#[derive(Input)]
pub struct AddProduct {
    name: String,
    price: Money,
}

pub async fn add_product(input: AddProduct) -> Result<Product> {
    Product::new(input.name, input.price)
}
```

**A query** that lists them · `modules/catalog/src/queries.rs`

```rust
#[derive(ReadModel)]
#[read(from = Product)]
pub struct ProductRow {
    name: String,
    price: Money,
}

pub async fn list_products(read: Read) -> Result<Vec<ProductRow>> {
    ProductRow::query().latest().limit(50).all(&read).await
}
```

**The routes**, one per endpoint · `modules/catalog/src/areas/web/routes.rs`

```rust
pub fn routes(routes: &mut Routes<Web>) {
    routes.screen("/products", "products", queries::list_products);
    routes
        .post("/products", actions::add_product)
        .then_screen("products", "products");
}
```

**The screen** that shows both · `modules/catalog/src/areas/web/screens/products.html`

```html
<Section title="Products">
  <Form id="add-product" post="/products" target="products">
    <Submit label="Add product" />
  </Form>
  <Table id="products" of={data} columns="name price" />
</Section>
```

</details>

From those files alone:

- **A page.** Server-rendered, with form fields, labels and a money input taken
  from `AddProduct`. The table updates in place without a reload.
- **An API.** The same URL answers `Accept: application/json` with the rows. No
  second handler.
- **Validation.** A bad price answers `422` with the message under its field.
  Without JavaScript, a successful post redirects back.
- **Security.** A cross-site post is refused with `403`. What the action returns
  is saved in one transaction once it succeeds.
- **Wiring and checks.** `sofie gen` writes the wiring; `sofie check` fails the
  build if a template binds a field the query does not return.
- **An app you can ask about.** `sofie routes` lists every endpoint;
  `sofie explain catalog.web.add_product` shows its input, an example body, the
  call flow and the screen it renders.

## How it works

<p align="center">
  <img src="https://raw.githubusercontent.com/sofie-rs/sofie/main/.github/assets/flow.svg" alt="You write aggregates, actions, queries, screens and routes; sofie gen and sofie check read them; Sofie derives pages, a JSON API, forms, validation, CSRF, migration checks, events, jobs, docs, OpenAPI, TypeScript, traces, metrics and MCP" width="100%">
</p>

The same model catches drift. Bind a field the query does not return, and the
build stops with the place and the fix:

```text
error[screen-binding]: `data[…].stock` at column 29 cannot be filled from the data of loader
`queries::list_products`: read model `ProductRow` has no field `stock`; its fields are name,
price, so it would render empty
  --> modules/catalog/src/areas/web/screens/products.html:6
   = help: bind a field the read model declares, or add the field to it
```

## Performance

The same shop, built once in Sofie and once in Loco, accounts included on both
sides.

<p align="center">
  <img src="https://raw.githubusercontent.com/sofie-rs/sofie/main/.github/assets/benchmark.svg" alt="Sofie against a Loco twin of the same shop: 24,313 vs 5,894 requests per second, 20.4 s vs 80.8 s clean build, 9.4 MB vs 32.6 MB binary, 365 vs 1,834 lines of app code" width="100%">
</p>
<p align="center"><sub>Measured by <code>bench/run.sh</code> on an Apple M3 Pro on 2026-10-16. <a href="https://sofie.rs/why/performance/">Methodology and caveats</a> · <a href="bench/results.md">raw numbers</a></sub></p>

## Features

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="https://raw.githubusercontent.com/sofie-rs/sofie/main/.github/assets/icons/screens.svg" alt="" width="28" height="28"><br>
      <b>Screens</b><br>
      One template format, rendered on the server and updated over htmx. <a href="https://sofie.rs/architecture/screens/">Svelte islands</a> with typed props where you need rich UI.
    </td>
    <td width="50%" valign="top">
      <img src="https://raw.githubusercontent.com/sofie-rs/sofie/main/.github/assets/icons/data.svg" alt="" width="28" height="28"><br>
      <b>Data</b><br>
      Aggregates with checked, zero-downtime migrations, typed queries, soft delete, slugs, audit and children rows.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="https://raw.githubusercontent.com/sofie-rs/sofie/main/.github/assets/icons/messages.svg" alt="" width="28" height="28"><br>
      <b>Messages</b><br>
      Transactional outbox, listeners, retried jobs and schedules, all on the database.
    </td>
    <td width="50%" valign="top">
      <img src="https://raw.githubusercontent.com/sofie-rs/sofie/main/.github/assets/icons/accounts.svg" alt="" width="28" height="28"><br>
      <b>Accounts</b><br>
      Sign-up, email links, password reset, passkeys, OAuth, TOTP, revocable sessions, impersonation, organizations and seats.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="https://raw.githubusercontent.com/sofie-rs/sofie/main/.github/assets/icons/saas.svg" alt="" width="28" height="28"><br>
      <b>SaaS packages</b><br>
      <a href="https://sofie.rs/features/billing/">Billing</a> with Stripe or Paddle, <a href="https://sofie.rs/features/mail-and-notifications/">mail and notifications</a>, <a href="https://sofie.rs/features/feature-flags/">feature flags</a>, <a href="https://sofie.rs/features/content/">content pages</a>.
    </td>
    <td width="50%" valign="top">
      <img src="https://raw.githubusercontent.com/sofie-rs/sofie/main/.github/assets/icons/services.svg" alt="" width="28" height="28"><br>
      <b>Data services</b><br>
      <a href="https://sofie.rs/features/data-services/">Search, storage and cache</a>, with Meilisearch, S3 and Redis when you need them.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="https://raw.githubusercontent.com/sofie-rs/sofie/main/.github/assets/icons/security.svg" alt="" width="28" height="28"><br>
      <b>Security</b><br>
      <a href="https://sofie.rs/features/security/">On by default</a>: CSRF, sealed <code>__Host-</code> cookies, rate limits, owner scoping, permissions, an allowlist for outgoing requests.
    </td>
    <td width="50%" valign="top">
      <img src="https://raw.githubusercontent.com/sofie-rs/sofie/main/.github/assets/icons/observability.svg" alt="" width="28" height="28"><br>
      <b>Observability</b><br>
      <a href="https://sofie.rs/features/observability/">Traces, logs, metrics, product events and health checks</a> without code, with personal data masked.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="https://raw.githubusercontent.com/sofie-rs/sofie/main/.github/assets/icons/testing.svg" alt="" width="28" height="28"><br>
      <b>Testing</b><br>
      A <a href="https://sofie.rs/features/testing/">test harness</a> with a movable clock, scaffolded tests, fixtures, fuzzing, load tests and seed data.
    </td>
    <td width="50%" valign="top">
      <img src="https://raw.githubusercontent.com/sofie-rs/sofie/main/.github/assets/icons/docs.svg" alt="" width="28" height="28"><br>
      <b>Docs</b><br>
      <a href="https://sofie.rs/features/generated-docs/">Architecture, flow, security and telemetry pages</a>, OpenAPI and TypeScript types, written from the app.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="https://raw.githubusercontent.com/sofie-rs/sofie/main/.github/assets/icons/agents.svg" alt="" width="28" height="28"><br>
      <b>Coding agents</b><br>
      A generated <code>AGENTS.md</code> and an <a href="https://sofie.rs/features/ai-agents/">MCP server</a> (<code>sofie mcp</code>) over the same app model.
    </td>
    <td width="50%" valign="top">
      <img src="https://raw.githubusercontent.com/sofie-rs/sofie/main/.github/assets/icons/deploy.svg" alt="" width="28" height="28"><br>
      <b>Deploy</b><br>
      <code>sofie build</code> makes one binary or image that runs as web, worker or both. <code>sofie split</code> moves a module into its own app later.
    </td>
  </tr>
</table>

## Learn more

| Where | What you find |
|---|---|
| [Getting started](https://sofie.rs/start/getting-started/) · [How Sofie works](https://sofie.rs/start/how-it-works/) | The first ten minutes |
| [Why Sofie](https://sofie.rs/why/philosophy/) | The problem, the principles and what they cost |
| [Architecture](https://sofie.rs/architecture/overview/) | Modules, contracts, aggregates and areas |
| [`examples/shop`](examples/shop) | The benchmarked shop: accounts, owned orders, events, an audit listener and an hourly job |
| [`examples/saas`](examples/saas) | A team task tracker sold by subscription: sign-up, teams with roles, plans and a trial, a live board, pages, staff impersonation and outgoing webhooks |
| [`docs/structure.md`](docs/structure.md) · [`docs/core.md`](docs/core.md) | The structure every app follows, and how the framework implements it |

## Road to 1.0

1.0 is a promise that the public API holds until 2.0. Before making it:

- [ ] A full audit round finds nothing of medium or high severity.
- [ ] The whole suite passes with every feature on, not only feature by feature.
- [ ] A real product, not only the example shop, is built on Sofie and the API
      changes it asks for are made.
- [ ] The public surface of `sofie-framework` and `sofie-cli` is reviewed and
      frozen.

## Repository layout

| Path | What it holds |
|---|---|
| [`crates/sofie`](crates/sofie) | The facade an app depends on (package `sofie-framework`, library `sofie`), re-exporting the other `sofie-*` crates behind features |
| [`crates/sofie-cli`](crates/sofie-cli) | The `sofie` command: `new`, `gen`, `check`, `dev`, `build`, `explain`, `mcp`, … (`sofie help` lists them) |
| [`examples/`](examples) | A [shop](examples/shop), a [SaaS task tracker](examples/saas), [Svelte islands](examples/islands) with typed props, and screens compiled into a [Svelte client area](examples/clients). They are only familiar domains; nothing in them is part of the framework |
| [`bench/`](bench) | Benchmarks and size limits checked against a Loco twin of the shop |

## Contributing

<details>
<summary><b>Set up, test and check a change</b></summary>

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

</details>

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in this work by you, as defined in the Apache-2.0 license, shall
be dual licensed as above, without any additional terms or conditions.
