import "server-only";

import { cookies } from "next/headers";
import { notFound, redirect } from "next/navigation";
import { cache } from "react";
import { type Group, type Role, uuid } from "./ledger";

export const sessionCookie = "duit_session";

export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
  ) {
    super(message);
  }
}

export async function api<T>(
  path: string,
  options: { method?: string; data?: unknown; authenticate?: boolean } = {},
): Promise<T> {
  const token =
    options.authenticate === false
      ? null
      : (await cookies()).get(sessionCookie)?.value;
  if (options.authenticate !== false && !token) {
    throw new ApiError(401, "Sign in to continue");
  }

  const origin =
    process.env.DUIT_API_URL ??
    (process.env.NODE_ENV === "development" ? "http://127.0.0.1:8080" : null);
  if (!origin) {
    throw new ApiError(503, "The ledger API is unavailable");
  }

  const headers = new Headers({ Accept: "application/json" });
  if (token) headers.set("Authorization", `Bearer ${token}`);
  if (options.data !== undefined)
    headers.set("Content-Type", "application/json");

  const accessId = process.env.DUIT_CF_ACCESS_CLIENT_ID;
  const accessSecret = process.env.DUIT_CF_ACCESS_CLIENT_SECRET;
  if (accessId && accessSecret) {
    headers.set("CF-Access-Client-Id", accessId);
    headers.set("CF-Access-Client-Secret", accessSecret);
  }

  let response: Response;
  try {
    response = await fetch(new URL(path, origin), {
      method: options.method ?? "GET",
      headers,
      body:
        options.data === undefined ? undefined : JSON.stringify(options.data),
      cache: "no-store",
      redirect: "error",
      signal: AbortSignal.timeout(10_000),
    });
  } catch {
    throw new ApiError(503, "The ledger API is unavailable");
  }

  if (!response.ok) {
    const body: { error?: unknown } | null = await response
      .json()
      .catch(() => null);
    const message =
      response.status >= 500
        ? "The ledger API is unavailable"
        : "The request failed";
    throw new ApiError(
      response.status,
      typeof body?.error === "string" ? body.error : message,
    );
  }

  if (response.status === 204) return undefined as T;
  return response.json() as Promise<T>;
}

export async function read<T>(path: string) {
  try {
    return await api<T>(path);
  } catch (error) {
    if (error instanceof ApiError && error.status === 401) redirect("/sign-in");
    if (error instanceof ApiError && error.status === 404) notFound();
    throw error;
  }
}

export const role = cache(
  async () => (await read<{ role: Role }>("/api/auth/session")).role,
);
export const groups = cache(() => read<Group[]>("/api/groups"));

export const getGroup = cache(async (id: string) => {
  if (!uuid.test(id)) notFound();
  const group = (await groups()).find((item) => item.id === id.toLowerCase());
  if (!group) notFound();
  return group;
});
