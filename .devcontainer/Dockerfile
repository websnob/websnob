FROM mcr.microsoft.com/devcontainers/rust:1-bookworm

USER root

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl gnupg \
    && rm -rf /var/lib/apt/lists/*

# PostgreSQL 16 + PostGIS (matches the Azure Postgres Flexible Server used in prod),
# Terraform (for an app's infrastructure/terraform.tf), Azure CLI (terraform's
# azurerm provider authenticates via `az login`), and musl-tools (for cross-compiling
# the deploy binary to x86_64-unknown-linux-musl).
RUN mkdir -p /usr/share/keyrings \
    && curl -fsSL https://www.postgresql.org/media/keys/ACCC4CF8.asc | gpg --dearmor -o /usr/share/keyrings/postgresql.gpg \
    && echo "deb [signed-by=/usr/share/keyrings/postgresql.gpg] https://apt.postgresql.org/pub/repos/apt bookworm-pgdg main" \
        > /etc/apt/sources.list.d/pgdg.list \
    && curl -fsSL https://apt.releases.hashicorp.com/gpg | gpg --dearmor -o /usr/share/keyrings/hashicorp.gpg \
    && echo "deb [signed-by=/usr/share/keyrings/hashicorp.gpg] https://apt.releases.hashicorp.com bookworm main" \
        > /etc/apt/sources.list.d/hashicorp.list \
    && curl -fsSL https://packages.microsoft.com/keys/microsoft.asc | gpg --dearmor -o /usr/share/keyrings/azure-cli.gpg \
    && echo "deb [arch=amd64 signed-by=/usr/share/keyrings/azure-cli.gpg] https://packages.microsoft.com/repos/azure-cli/ bookworm main" \
        > /etc/apt/sources.list.d/azure-cli.list \
    && apt-get update \
    && apt-get install -y --no-install-recommends \
        postgresql-16 \
        postgresql-16-postgis-3 \
        postgresql-client-16 \
        libpq-dev \
        pkg-config \
        terraform \
        azure-cli \
        musl-tools \
    && rm -rf /var/lib/apt/lists/*

RUN rustup target add x86_64-unknown-linux-musl

# dbmate (migrations, see docs/guides/migrations.md) and diesel_cli (schema regeneration)
RUN curl -fsSL -o /usr/local/bin/dbmate https://github.com/amacneil/dbmate/releases/latest/download/dbmate-linux-amd64 \
    && chmod +x /usr/local/bin/dbmate
RUN cargo install diesel_cli --no-default-features --features postgres

# The base image's default sudoers rule only lets vscode run commands as root
# (ALL=(root) NOPASSWD:ALL), not as arbitrary users - postCreate.sh also needs
# `sudo -u postgres ...` to create the local dev role, so widen the target user.
RUN echo "vscode ALL=(ALL) NOPASSWD:ALL" > /etc/sudoers.d/postgresql-service
