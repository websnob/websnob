# websnob CLI

`websnob` builds, deploys and operates any websnob app in this workspace. It has almost no settings: an app that follows the conventions below works without configuration.

Run it from anywhere in the workspace:

```bash
cargo run -q -p websnob_cli -- [--project <app>] <command>
```

## Choosing the app

`--project <app>` (or `WEBSNOB_PROJECT=<app>`) names the app crate, e.g. `--project myapp`. Without it, the CLI uses the workspace's `default-members`, which must then list exactly one crate.

## `websnob.toml`

Each app may have a `websnob.toml` next to its `Cargo.toml`. Every key is optional, and unknown keys are an error.

```toml
[server]
user = "deploy"                           # SSH login user; default: ssh's own config decides
ssh_key = "~/.ssh/id_ed25519"             # SSH private key; default: ssh's own config decides
staging = true                            # the app has a staging server next to prod; default: false

[build]
target = "x86_64-unknown-linux-musl"      # target triple of the shipped binary; this is the default
```

## Environments

Env names are fixed: `prod`, and `staging` if `server.staging` is on. Locally there are `dev` and `test` too.

- **With staging:** `deploy` goes to staging, and `promote` copies what staging runs to prod.
- **Without staging:** `deploy` goes straight to prod, and `promote` is an error.

Commands that take `--env` only offer the envs the app has, and skip the prompt when there is only one.

## App layout

For an app crate `<app>`:

| Path | What | Required |
|---|---|---|
| `<app>/Cargo.toml` | The app crate. Its binary is also named `<app>`. | yes |
| `<app>/secrets.encrypted` | Encrypted TOML settings, see [Secrets](#secrets). | yes |
| `<app>/MASTER_KEY` | The key for those secrets. Gitignored. | yes, here or in a parent folder |
| `<app>/infrastructure/` | Terraform, compose and Caddy files, see [Infrastructure](#infrastructure). | yes |
| `<app>/websnob.toml` | CLI settings. | no |
| `<app>/migrations/*.sql` | dbmate migrations. Without them, deploys don't migrate. | no |
| `<app>/static/` | The app's static files. Without them, only websnob's are served. | no |
| `<app>_models/src/schema.sql` | dbmate's schema dump, which `reset` loads. `dump --schema-only` writes a file in the same format, to compare with it. | for `reset` |
| a `seed` binary in `<app>` | Run by `seed`. | for `seed` |
| `<app>_load_tests` crate | A goose load test, run briefly after every deploy and promote. | no |

## Secrets

`secrets.encrypted` is TOML once decrypted. Top-level keys are the dev values, and the `[test]`, `[prod]` and `[staging]` sections override them per env. The CLI and the app look for `secrets.encrypted` and `MASTER_KEY` in the app's folder first, then in each parent folder.

Settings the CLI itself reads:

- `DATABASE_HOST`, `DATABASE_NAME`, and optionally `DATABASE_PORT`, `DATABASE_USER`, `DATABASE_PASSWORD` and `DATABASE_SSLMODE`: for migrations, `psql`, `dump` and `restore`. `secrets exec` also passes on a `DATABASE_URL` built from them, for dbmate and the diesel CLI.
- `DOMAIN`: the host the smoke test targets.

Give each app its own `MASTER_KEY`: deploys upload the key to the app's servers. To make a key and secrets for a new app:

```bash
cargo run -q -p websnob_cli -- --project <app> secrets generate-key <app>/MASTER_KEY
cargo run -q -p websnob_cli -- --project <app> secrets edit
```

## Infrastructure

Terraform is required, and its state is local to `<app>/infrastructure`. The CLI relies on these names:

- **Apply target:** `terraform_data.<env>`. `deploy` runs `terraform apply -target=terraform_data.<env>`, so that resource must depend on everything the env needs.
- **Outputs:** `<env>_server_ip` for the server's IP. The database's `<env>_db_host` is not read by the CLI; it is the value for `DATABASE_HOST` in the secrets.
- **Compose and Caddy:** `compose.<env>.yml` and `Caddyfile.<env>`. They are uploaded as `compose.yml` and `Caddyfile`.
- **App container:** the compose service for the app is called `<app>_<env>`. It runs `/app/server` with `WEBSNOB_ENV=<env>`.

## Servers

Every app lives in `/opt/myapp` on its own servers:

```
/opt/myapp/
  <app>                  the release binary
  secrets.encrypted
  MASTER_KEY             mode 600
  compose.yml
  Caddyfile
  migrations/            only when the app has migrations
  static/<app>/          the app's static files
  static/websnob/        websnob's static files
```

The servers need:

- `docker` with the Compose plugin, usable without `sudo`: the SSH user must be in the `docker` group
- `rsync`
- `dbmate`
- the Postgres client tools: `psql`, `pg_dump` and `pg_restore`
- passwordless `sudo` for the SSH user
- an existing `/opt/myapp`

`demo/infrastructure/terraform.tf` sets them up with cloud-init. Ubuntu already ships `rsync`.

Locally, `deploy` needs `terraform`, `ssh`, `scp`, `rsync`, and the Rust target from `build.target` (`rustup target add <target>`). Terraform uses your Azure CLI login, so run `az login` with an account that can create resources in the subscription.

## What `deploy` does

1. Refuses to run with uncommitted changes, untracked files included.
2. Decrypts the secrets, to prove they match the key it will upload.
3. Builds `cargo build --release -p <app> --bin <app> --target <build.target>`.
4. Runs `terraform apply -target=terraform_data.<env>`.
5. Uploads the migrations and runs `dbmate up`, or removes old migrations from the server when the app has none.
6. Uploads the secrets, key, compose file and Caddyfile.
7. Uploads the app's and websnob's static files.
8. Uploads the binary, restarts the app container and reloads Caddy.
9. Prunes old static files, then runs the smoke test if there is a `<app>_load_tests` crate.

## What `promote` does

`promote` ships what staging runs to prod. It does not run Terraform: prod must already be provisioned, for example with `terraform apply -target=terraform_data.prod` in `infrastructure/`.

1. Copies the migrations from staging and runs `dbmate up` on prod, if staging has migrations.
2. Copies the secrets and key from staging.
3. Uploads the prod compose file and Caddyfile from the checkout.
4. Copies the static files from staging.
5. Copies the binary from staging, restarts the app container and reloads Caddy.
6. Prunes old static files, then runs the smoke test against prod.

## A new app

`demo` (with `demo_models`) is the template for new apps: sign in and out, an items CRUD with its tests, a seed, and prod infrastructure without staging. To add another app:

```bash
cargo run -q -p websnob_cli -- new <app>
```

This copies `demo/` and `demo_models/` to `<app>/` and `<app>_models/`, replacing `demo`, `Demo` and `DEMO` in file names and text, adds both crates to the workspace `members`, and writes a new `MASTER_KEY` and `secrets.encrypted` with local `<app>_dev` and `<app>_test` databases. The demo's `MASTER_KEY`, secrets and Terraform state are never copied.

The template is built into the CLI: `build.rs` embeds `demo/` and `demo_models/`, without those files, behind the default `template` feature (`websnob` depends on the CLI without it, so apps neither carry the template nor rebuild when it changes). When the workspace has its own `demo/` and `demo_models/`, `new` copies those instead, so a change to the demo shows up in the next new app without rebuilding the CLI. `cargo test -p <app>` works right away. Then, before the first deploy:

1. Fill in the `[prod]` secrets with `websnob --project <app> secrets edit`: the database password and `DOMAIN`. Put the same domain in `infrastructure/Caddyfile.prod`.
2. Check `websnob.toml` and the SSH key in `infrastructure/terraform.tf`, which default to `azureuser` and `~/.ssh/id_ed25519`.
3. Write `infrastructure/terraform.tfvars` with `azure_subscription_id` and the Postgres password. The file is gitignored.
4. Run `terraform init` in `infrastructure/`.
5. Commit the new app, including `infrastructure/.terraform.lock.hcl`: `deploy` refuses untracked files. Then run `websnob --project <app> deploy`.
6. Point the domain's A record at `terraform output prod_server_ip`. Caddy gets the certificate once DNS resolves.

`cargo test -p websnob_cli` also checks that the template still makes a working app (`tests/new_app.rs`). It runs `websnob new new_app_check` outside any workspace, in `target/tmp/new_app/`, from the embedded template, checks no `demo` is left in it, points its crates.io dependencies on the framework at this checkout with `[patch.crates-io]`, then runs `cargo test` and `cargo check --release` on the new app. The first run compiles every dependency (about 5 minutes); after that it takes seconds. It uses the local Postgres, leaving a `new_app_check_test` database behind, and keeps the app when it fails, so you can look at it.

A packaged crate holds nothing outside its own folder, so `./publish-crates.sh` copies the committed `demo/` and `demo_models/` into `websnob_cli/template/` while it publishes, with their `Cargo.toml` files named `Cargo.toml.template` (cargo leaves out any folder with a `Cargo.toml`). `build.rs` embeds that copy when it is there, and the workspace's `demo/` otherwise. Try it with `./publish-crates.sh --dry-run`.
