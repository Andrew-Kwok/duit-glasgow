"use server";

import { revalidatePath } from "next/cache";
import { cookies } from "next/headers";
import { redirect } from "next/navigation";
import { api, ApiError, sessionCookie } from "@/lib/api";
import { type Group, uuid } from "@/lib/ledger";

export type FormState = { error?: string; message?: string };

function field(data: FormData, name: string) {
  const value = data.get(name);
  return typeof value === "string" ? value : "";
}

function errorState(error: unknown): FormState {
  if (error instanceof ApiError) {
    if (error.status === 401) redirect("/sign-in");
    return { error: error.message };
  }
  throw error;
}

export async function signIn(_: FormState, data: FormData): Promise<FormState> {
  let session: { token: string; expires_at: string };
  try {
    session = await api("/api/auth/login", {
      method: "POST",
      authenticate: false,
      data: {
        username: field(data, "username"),
        password: field(data, "password"),
      },
    });
  } catch (error) {
    if (error instanceof ApiError && error.status === 401) {
      return { error: "Check your username and password." };
    }
    return errorState(error);
  }
  (await cookies()).set(sessionCookie, session.token, {
    httpOnly: true,
    secure: process.env.NODE_ENV === "production",
    sameSite: "lax",
    path: "/",
    expires: new Date(session.expires_at),
  });
  redirect("/groups");
}

export async function signOut(): Promise<FormState> {
  try {
    await api("/api/auth/logout", { method: "POST" });
  } catch (error) {
    if (!(error instanceof ApiError && error.status === 401))
      return errorState(error);
  }
  (await cookies()).delete(sessionCookie);
  redirect("/sign-in");
}

export async function createGroup(
  _: FormState,
  data: FormData,
): Promise<FormState> {
  let group: Group;
  try {
    group = await api("/api/groups", {
      method: "POST",
      data: { name: field(data, "name") },
    });
  } catch (error) {
    return errorState(error);
  }
  revalidatePath("/groups", "layout");
  redirect(`/groups/${group.id}`);
}

export async function addParticipant(
  id: string,
  _: FormState,
  data: FormData,
): Promise<FormState> {
  if (!uuid.test(id)) return { error: "Invalid group" };
  try {
    await api(`/api/groups/${id}/participants`, {
      method: "POST",
      data: { name: field(data, "name") },
    });
  } catch (error) {
    return errorState(error);
  }
  revalidatePath(`/groups/${id}`);
  revalidatePath(`/groups/${id}/participants`);
  return { message: "Participant added." };
}

export async function addExpense(
  id: string,
  _: FormState,
  data: FormData,
): Promise<FormState> {
  if (!uuid.test(id)) return { error: "Invalid group" };
  const items = data.getAll("itemIndex").map((index) => ({
    name: field(data, `item-${index}-name`),
    quantity: Number(field(data, `item-${index}-quantity`)),
    price: field(data, `item-${index}-price`),
    tax_rate: field(data, `item-${index}-tax`) || null,
    participant_ids: data.getAll(`item-${index}-participants`),
  }));
  try {
    await api(`/api/groups/${id}/expenses`, {
      method: "POST",
      data: {
        name: field(data, "name"),
        date: field(data, "date"),
        currency: field(data, "currency"),
        paid_by: field(data, "paidBy"),
        store: field(data, "store") || null,
        items,
      },
    });
  } catch (error) {
    return errorState(error);
  }
  revalidatePath("/groups", "layout");
  redirect(`/groups/${id}/transactions`);
}

export async function addTransfer(
  id: string,
  _: FormState,
  data: FormData,
): Promise<FormState> {
  if (!uuid.test(id)) return { error: "Invalid group" };
  const converted = field(data, "converted") === "on";
  try {
    await api(`/api/groups/${id}/transfers`, {
      method: "POST",
      data: {
        from_participant_id: field(data, "sender"),
        to_participant_id: field(data, "recipient"),
        date: field(data, "date"),
        amount: field(data, converted ? "settledAmount" : "amount"),
        currency: field(data, converted ? "settledCurrency" : "currency"),
        notes: field(data, "notes") || null,
        sent_amount: converted ? field(data, "amount") : null,
        sent_currency: converted ? field(data, "currency") : null,
      },
    });
  } catch (error) {
    return errorState(error);
  }
  revalidatePath("/groups", "layout");
  redirect(`/groups/${id}/transactions`);
}

export async function removeTransaction(
  id: string,
  kind: "expense" | "transfer",
  transactionId: string,
): Promise<FormState> {
  if (!uuid.test(id) || !uuid.test(transactionId))
    return { error: "Invalid transaction" };
  const resource = kind === "expense" ? "expenses" : "transfers";
  try {
    await api(`/api/groups/${id}/${resource}/${transactionId}`, {
      method: "DELETE",
    });
  } catch (error) {
    return errorState(error);
  }
  revalidatePath("/groups", "layout");
  redirect(`/groups/${id}/transactions`);
}

export async function archiveGroup(
  id: string,
  archived: boolean,
): Promise<FormState> {
  if (!uuid.test(id)) return { error: "Invalid group" };
  try {
    await api(`/api/groups/${id}/archive`, {
      method: archived ? "POST" : "DELETE",
    });
  } catch (error) {
    return errorState(error);
  }
  revalidatePath("/groups", "layout");
  return { message: archived ? "Group archived." : "Group unarchived." };
}

export async function removeGroup(
  id: string,
  _: FormState,
  data: FormData,
): Promise<FormState> {
  if (!uuid.test(id)) return { error: "Invalid group" };
  try {
    await api(`/api/groups/${id}`, {
      method: "DELETE",
      data: { name: field(data, "name") },
    });
  } catch (error) {
    return errorState(error);
  }
  revalidatePath("/groups", "layout");
  redirect("/groups");
}
