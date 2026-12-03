# Duit Glasgow API

Axum serves group, participant, expense, transfer, and balance endpoints backed by PostgreSQL. This service handles local password sign-in and sends an expiring session token to the caller.

## Run locally

Set `DATABASE_URL` to a fresh development database you own or to a database with the existing SQLx migration history. The database role needs write access. Run from the repository root.

```sh
cargo run --manifest-path backend/Cargo.toml -- migrate
cargo run --manifest-path backend/Cargo.toml -- set-password admin admin
cargo run --manifest-path backend/Cargo.toml -- set-password user shared_user
cargo run --manifest-path backend/Cargo.toml -- serve
```

The password commands prompt privately. Usernames use 3–64 ASCII letters, numbers, periods, underscores, or hyphens and start with a letter or number. Passwords are at least 15 characters. Re-running the command for an existing account revokes its sessions. The server binds to `127.0.0.1:8080` by default. Override this with `BIND_ADDR` when running inside the intended private network.

## HTTP endpoints

Call `POST /api/auth/login` with `username` and `password` as JSON. Its `token` goes in `Authorization: Bearer <token>` for authenticated calls. The response also includes the role and expiration. `POST /api/auth/logout` revokes that token.

| Method and path | Action |
| --- | --- |
| `GET /health` | Check the database connection |
| `GET /api/currencies` | List the configured currency codes |
| `GET /api/groups` | List groups and their settlement status |
| `POST /api/groups` | Create a group with a `name`, Admin only |
| `GET /api/groups/{group_id}/participants` | List the group's participants |
| `POST /api/groups/{group_id}/participants` | Add a participant with a `name`, Admin only |
| `POST /api/groups/{group_id}/expenses` | Record an expense and its item splits |
| `POST /api/groups/{group_id}/transfers` | Record a same-currency repayment |
| `GET /api/groups/{group_id}/balances` | Read balances by participant and currency |

An expense contains a `name`, ISO `date`, `currency`, `paid_by` participant ID, optional `store`, and `items`. Each item has a `name`, positive integer `quantity`, decimal-string `price`, optional decimal-string `tax_rate` in percent, and a list of distinct `participant_ids`. The backend splits each item equally among its selected participants, and allocates any residual share units in request order. The response includes the expense `id` and decimal-string `total_amount`.

A transfer contains `from_participant_id`, `to_participant_id`, ISO `date`, `currency`, decimal-string `amount`, and optional `notes`. Balances are returned as decimal strings. Both roles may record expenses and transfers in active groups. Archived groups allow reads.

## Test

```sh
cargo test --manifest-path backend/Cargo.toml
```

For the live PostgreSQL integration test, set `TEST_DATABASE_URL` to a **fresh disposable database** whose name starts with `glasgow_test_`. Then run:

```sh
cargo test --manifest-path backend/Cargo.toml -- --ignored
```

The integration test applies all migrations and creates test accounts and records in that database.
