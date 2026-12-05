# Duit Glasgow API

Axum serves the ledger API. PostgreSQL stores the ledger data. Axum checks passwords and issues session tokens.

## Run locally

Set `DATABASE_URL` to a development database. Use an empty database or a database with the existing SQLx migration history in `public`. Use a database role with write access.

Run these commands from the repository root.

```sh
cargo run --manifest-path backend/Cargo.toml -- migrate
cargo run --manifest-path backend/Cargo.toml -- set-password admin admin
cargo run --manifest-path backend/Cargo.toml -- set-password user shared_user
cargo run --manifest-path backend/Cargo.toml -- serve
```

The password commands ask for passwords without showing them on the screen. Use at least 15 characters for each password. Changing an account's password revokes its sessions.

Use 3 to 64 characters for a username. Start with an ASCII letter or digit. Use only ASCII letters, digits, periods, underscores, and hyphens.

Axum listens on `127.0.0.1:8080` by default. Set `BIND_ADDR` to change the port or to use another loopback address.

## Remote access

Run an HTTPS reverse proxy on the same host as Axum. Forward requests to the loopback address and port in `BIND_ADDR`. Use the HTTPS URL for API requests.

Set `TRUST_LOCAL_PROXY=1` for this deployment. Configure the proxy to replace `X-Real-IP` with the IP address of the client connection. Enable this setting only on a host where you trust programs that can reach the Axum port.

## Sign in and sign out

Send `username` and `password` as JSON to `POST /api/auth/login`. The response contains the session token, role, and expiration time.

The sign-in limit applies to each client IP and account pair. Clients that share an IP also share this limit. After five checks for the same account, Axum accepts one check every two seconds across all clients. A successful sign-in clears the account count.

Use the `Authorization: Bearer <token>` header for authenticated requests. Call `POST /api/auth/logout` to revoke the token.

## Ledger endpoints

| Method and path | Action |
| --- | --- |
| `GET /health` | Check the database connection |
| `GET /api/auth/session` | Read the current session role |
| `GET /api/currencies` | List the configured currency codes |
| `GET /api/groups` | List groups and their settlement status |
| `POST /api/groups` | Create a group with a `name` (Admin only) |
| `POST /api/groups/{group_id}/archive` | Archive a group (Admin only) |
| `DELETE /api/groups/{group_id}/archive` | Unarchive a group (Admin only) |
| `DELETE /api/groups/{group_id}` | Delete an archived group (Admin only) |
| `GET /api/groups/{group_id}/participants` | List the group's participants |
| `POST /api/groups/{group_id}/participants` | Add a participant with a `name` (Admin only) |
| `POST /api/groups/{group_id}/expenses` | Record an expense and its item splits |
| `GET /api/groups/{group_id}/expenses/{id}` | Read the expense items and split participants |
| `DELETE /api/groups/{group_id}/expenses/{id}` | Delete an expense and its items |
| `POST /api/groups/{group_id}/transfers` | Record a transfer |
| `DELETE /api/groups/{group_id}/transfers/{id}` | Delete a transfer |
| `GET /api/groups/{group_id}/transactions` | List the group transactions |
| `GET /api/groups/{group_id}/balances` | Read balances by participant and currency |
| `GET /api/groups/{group_id}/spending` | Read spending by participant and currency |
| `GET /api/groups/{group_id}/currency-preferences` | Rank currencies from the last five transactions of each type |

Both roles can record expenses and transfers in active groups. Both roles can delete those transactions. Archived groups allow read access. The API returns balances as decimal strings.

To delete an archived group, send its exact `name` as JSON.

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

Axum rounds each line total to the currency's minor unit. It divides that total among the selected participants. It assigns each leftover minor unit to the next participant in `participant_ids` order. The response contains the expense `id` and the `total_amount` as a decimal string.

### Transfers

Set `from_participant_id` to the sender ID. Set `to_participant_id` to the recipient ID. Send the ISO `date`. Set `currency` to the settlement currency. Use a decimal string for the settlement `amount`. Include `notes` if necessary.

For a transfer between currencies, send the two additional fields. Use `sent_currency` for the currency sent. Use a decimal string for `sent_amount`. The API uses the settlement amount to calculate balances.

### Transaction pages

Use `kind=expense` to list expenses. Use `kind=transfer` to list transfers. The default `kind=all` lists both types. Set `page` to the page number. The first page is page 1. Use `limit` to set the page size. The default and maximum page size is 20.

## Test

```sh
cargo test --manifest-path backend/Cargo.toml
```

To run the PostgreSQL integration test, set `TEST_DATABASE_URL` to an empty disposable database. Use a database name that starts with `glasgow_test_`.

```sh
cargo test --manifest-path backend/Cargo.toml -- --ignored
```

The test applies the migrations. It creates test accounts and ledger records.
