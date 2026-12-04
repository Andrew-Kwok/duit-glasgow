# Duit Glasgow API

Axum serves the ledger API. PostgreSQL stores the ledger data. Axum checks passwords and issues session tokens.

## Run locally

Set `DATABASE_URL` to a development database. Use an empty database or a database with the existing SQLx migration history. Use a database role with write access.

Run these commands from the repository root.

```sh
cargo run --manifest-path backend/Cargo.toml -- migrate
cargo run --manifest-path backend/Cargo.toml -- set-password admin admin
cargo run --manifest-path backend/Cargo.toml -- set-password user shared_user
cargo run --manifest-path backend/Cargo.toml -- serve
```

The password commands ask for passwords without showing them on the screen. Use at least 15 characters for each password. Changing an account's password revokes its sessions.

Use 3 to 64 characters for a username. Start with an ASCII letter or digit. Use only ASCII letters, digits, periods, underscores, and hyphens.

Axum listens on `127.0.0.1:8080` by default. Set `BIND_ADDR` to listen on a different address in the private network.

## Sign in and sign out

Send `username` and `password` as JSON to `POST /api/auth/login`. The response contains the session token, role, and expiration time.

Use the `Authorization: Bearer <token>` header for authenticated requests. Call `POST /api/auth/logout` to revoke the token.

## Ledger endpoints

| Method and path | Action |
| --- | --- |
| `GET /health` | Check the database connection |
| `GET /api/currencies` | List the configured currency codes |
| `GET /api/groups` | List groups and their settlement status |
| `POST /api/groups` | Create a group with a `name` (Admin only) |
| `GET /api/groups/{group_id}/participants` | List the group's participants |
| `POST /api/groups/{group_id}/participants` | Add a participant with a `name` (Admin only) |
| `POST /api/groups/{group_id}/expenses` | Record an expense and its item splits |
| `POST /api/groups/{group_id}/transfers` | Record a same-currency transfer |
| `GET /api/groups/{group_id}/balances` | Read balances by participant and currency |

Both roles can record expenses and transfers in active groups. Archived groups allow read access. The API returns balances as decimal strings.

### Expenses

Send the expense `name`, ISO `date`, and `currency`. Set `paid_by` to the payer's participant ID. Include the line items in `items`. Use `store` for the optional store name.

For each item, send these fields.

| Field | Value |
| --- | --- |
| `name` | Item name |
| `quantity` | Positive integer |
| `price` | Decimal string |
| `tax_rate` | Optional tax rate in percent as a decimal string |
| `participant_ids` | List of distinct participant IDs |

Axum splits each item equally among its selected participants. The response contains the expense `id` and the `total_amount` as a decimal string.

### Transfers

Set `from_participant_id` to the sender ID. Set `to_participant_id` to the recipient ID. Send the ISO `date` and `currency`. Use a decimal string for `amount`. Include `notes` if necessary.

## Test

```sh
cargo test --manifest-path backend/Cargo.toml
```

To run the PostgreSQL integration test, set `TEST_DATABASE_URL` to an empty disposable database. Use a database name that starts with `glasgow_test_`.

```sh
cargo test --manifest-path backend/Cargo.toml -- --ignored
```

The test applies the migrations. It creates test accounts and ledger records.
