export type Role = "admin" | "user";

export type Group = {
  id: string;
  name: string;
  archived_at: string | null;
  all_settled: boolean;
};

export type Participant = { id: string; name: string };
export type TransactionKind = "expense" | "transfer";

export type Transaction = {
  id: string;
  kind: TransactionKind;
  name: string;
  date: string;
  currency: string;
  amount: string;
  sender: string;
  recipient: string | null;
  note: string | null;
  sent_amount: string | null;
  sent_currency: string | null;
};

export type ExpenseDetail = {
  id: string;
  item_name: string;
  quantity: number;
  price: string;
  tax_rate: string;
  total: string;
  participants: string[];
};

export type TransactionPage = {
  transactions: Transaction[];
  has_next: boolean;
};
export type Spending = {
  participant_id: string;
  currency: string;
  amount: string;
};
export type Balances = {
  all_settled: boolean;
  balances: { participant_id: string; currency: string; balance: string }[];
};
export type CurrencyPreferences = { expense: string[]; transfer: string[] };

export const uuid = /^[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/i;

export function money(amount: string, currency: string) {
  const [whole, fraction = ""] = amount.split(".");
  const grouped = whole.replace(/\B(?=(\d{3})+(?!\d))/g, ",");
  const decimals = fraction
    .replace(/0+$/, "")
    .padEnd(currency === "JPY" ? 0 : 2, "0");
  return `${currency} ${grouped}${decimals && `.${decimals}`}`;
}

export function displayDate(date: string) {
  return new Intl.DateTimeFormat("en-GB", {
    dateStyle: "medium",
    timeZone: "UTC",
  }).format(new Date(date));
}

export function rankedCurrencies(currencies: string[], preferred: string[]) {
  const ordered = preferred.length ? preferred : ["SGD"];
  return [...new Set([...ordered, ...currencies])].filter((code) =>
    currencies.includes(code),
  );
}
