# Duit Glasgow

Track shared expenses and transfers in separate group ledgers. Next.js displays the ledgers and calls Axum from the server. Axum checks the user's permissions. PostgreSQL stores the ledger data.

## Run locally

Use Node.js 22. Use a development PostgreSQL database. Start Axum with the [API setup instructions](../backend/README.md).

Run these commands from the `frontend/` directory.

```sh
npm ci
npm run dev
```

Open <http://localhost:3000>. The development app uses `http://127.0.0.1:8080` for Axum by default. Set `DUIT_API_URL` in `.env.local` if Axum listens on a different address.

## Vercel

Set the Vercel Root Directory to `frontend`. Set `DUIT_API_URL` to the HTTPS origin for Axum.

If the origin uses Cloudflare Access, set `DUIT_CF_ACCESS_CLIENT_ID` in the Vercel environment. Set `DUIT_CF_ACCESS_CLIENT_SECRET` in the same environment. Next.js uses these values on the server for requests to the configured origin.

## Checks

```sh
npm run typecheck
npm run build
```
