import { ArrowLeft, ArrowLeftRight, ArrowRight, Plus, X } from "lucide-react";
import Link from "next/link";
import { removeTransaction } from "@/app/actions";
import { ActionForm } from "@/app/components/action-form";
import { ArchiveNotice } from "@/app/components/status";
import { ExpenseForm, TransferForm } from "@/app/components/transaction-form";
import { TransactionLink } from "@/app/components/transaction-link";
import { getGroup, read } from "@/lib/api";
import {
  displayDate,
  money,
  rankedCurrencies,
  type CurrencyPreferences,
  type ExpenseDetail,
  type Group,
  type Participant,
  type Transaction,
  type TransactionKind,
  type TransactionPage,
} from "@/lib/ledger";

export const metadata = { title: "Transactions" };

const filters = [
  { kind: "all", label: "All" },
  { kind: "expense", label: "Expenses" },
  { kind: "transfer", label: "Transfers" },
] as const;

type Filter = (typeof filters)[number]["kind"];

function transactionUrl(
  base: string,
  options: {
    kind?: Filter;
    page?: number;
    open?: string;
    create?: TransactionKind;
  } = {},
) {
  const query = new URLSearchParams();
  if (options.kind && options.kind !== "all") query.set("kind", options.kind);
  if (options.page && options.page > 1) query.set("page", String(options.page));
  if (options.open) query.set("open", options.open);
  if (options.create) query.set("new", options.create);
  return query.size ? `${base}?${query}` : base;
}

function Editor({
  group,
  mode,
  participants,
  currencies,
  close,
}: {
  group: Group;
  mode: TransactionKind;
  participants: Participant[];
  currencies: string[];
  close: string;
}) {
  const expense = mode === "expense";
  const minimum = expense ? 1 : 2;
  return (
    <section
      className="panel editor transaction-editor"
      aria-labelledby="editor-title"
    >
      <div className="section-heading">
        <h2 id="editor-title">{expense ? "Add expense" : "Record transfer"}</h2>
        <Link href={close} className="button subtle">
          <X size={16} aria-hidden /> Close form
        </Link>
      </div>
      {participants.length < minimum ? (
        <p className="muted">
          Add {expense ? "a participant" : "at least two participants"} on the{" "}
          <Link className="text-link" href={`/groups/${group.id}/participants`}>
            Participants page
          </Link>{" "}
          first.
        </p>
      ) : expense ? (
        <ExpenseForm
          groupId={group.id}
          participants={participants}
          currencies={currencies}
        />
      ) : (
        <TransferForm
          groupId={group.id}
          participants={participants}
          currencies={currencies}
        />
      )}
    </section>
  );
}

function TransactionDetails({
  group,
  transaction,
  items,
  close,
}: {
  group: Group;
  transaction: Transaction;
  items: ExpenseDetail[];
  close: string;
}) {
  return (
    <section
      className="panel editor transaction-editor"
      aria-labelledby="transaction-detail-title"
    >
      <div className="section-heading">
        <h2 id="transaction-detail-title">{transaction.name}</h2>
        <Link href={close} className="button subtle">
          <X size={16} aria-hidden /> Close details
        </Link>
      </div>
      <div className="detail-summary">
        <div>
          <p>
            {transaction.kind === "expense"
              ? `Paid by ${transaction.sender}`
              : `${transaction.sender} → ${transaction.recipient}`}
          </p>
          <p className="muted">
            {displayDate(transaction.date)}
            {transaction.note && ` · ${transaction.note}`}
          </p>
        </div>
        <div>
          <strong>{money(transaction.amount, transaction.currency)}</strong>
          {transaction.sent_amount && transaction.sent_currency && (
            <p className="muted">
              Sent {money(transaction.sent_amount, transaction.sent_currency)}
            </p>
          )}
        </div>
      </div>
      {items.length > 0 && (
        <ul className="detail-items">
          {items.map((item) => (
            <li key={item.id}>
              <div>
                <strong>{item.item_name}</strong>
                <p className="muted">
                  {item.quantity} × {money(item.price, transaction.currency)}
                  {Number(item.tax_rate) > 0 &&
                    ` + ${Number(item.tax_rate)}% tax`}
                </p>
                <p>
                  Split among{" "}
                  {item.participants.join(", ") || "no participants"}
                </p>
              </div>
              <strong>{money(item.total, transaction.currency)}</strong>
            </li>
          ))}
        </ul>
      )}
      {!group.archived_at && (
        <details className="delete-details">
          <summary>Delete {transaction.kind}</summary>
          <p className="muted">
            Permanently remove this {transaction.kind} and recalculate the
            balances?
          </p>
          <ActionForm
            action={removeTransaction.bind(
              null,
              group.id,
              transaction.kind,
              transaction.id,
            )}
            submit={`Confirm delete ${transaction.kind}`}
            buttonClass="button danger"
          />
        </details>
      )}
    </section>
  );
}

export default async function TransactionsPage({
  params,
  searchParams,
}: {
  params: Promise<{ groupId: string }>;
  searchParams: Promise<Record<string, string | string[] | undefined>>;
}) {
  const [{ groupId }, query] = await Promise.all([params, searchParams]);
  const group = await getGroup(groupId);
  const base = `/groups/${group.id}/transactions`;
  const apiPath = `/api/groups/${group.id}`;
  const kind =
    filters.find((filter) => filter.kind === query.kind)?.kind ?? "all";
  const page =
    typeof query.page === "string" && /^\d{1,9}$/.test(query.page)
      ? Math.max(1, Number(query.page))
      : 1;
  const create =
    !group.archived_at && (query.new === "expense" || query.new === "transfer")
      ? query.new
      : null;
  const [feed, formData] = await Promise.all([
    read<TransactionPage>(`${apiPath}/transactions?kind=${kind}&page=${page}`),
    create &&
      Promise.all([
        read<Participant[]>(`${apiPath}/participants`),
        read<string[]>("/api/currencies"),
        read<CurrencyPreferences>(`${apiPath}/currency-preferences`),
      ]),
  ]);
  const selected = feed.transactions.find(
    (transaction) => query.open === `${transaction.kind}:${transaction.id}`,
  );
  const items =
    selected?.kind === "expense"
      ? await read<ExpenseDetail[]>(`${apiPath}/expenses/${selected.id}`)
      : [];
  const close = transactionUrl(base, { kind, page });

  return (
    <>
      <header className="page-header">
        <div>
          <h1>Transactions</h1>
          <p>{group.name}</p>
        </div>
        {!group.archived_at && (
          <div className="actions">
            <Link
              className="button"
              href={transactionUrl(base, { kind, page, create: "transfer" })}
            >
              <ArrowLeftRight size={16} aria-hidden /> Record transfer
            </Link>
            <Link
              className="button primary"
              href={transactionUrl(base, { kind, page, create: "expense" })}
            >
              <Plus size={18} aria-hidden /> Add expense
            </Link>
          </div>
        )}
      </header>
      <ArchiveNotice group={group} />
      {create && formData && (
        <Editor
          group={group}
          mode={create}
          participants={formData[0]}
          close={close}
          currencies={rankedCurrencies(
            formData[1],
            create === "transfer" && formData[2].transfer.length
              ? formData[2].transfer
              : formData[2].expense,
          )}
        />
      )}
      {selected && (
        <TransactionDetails
          group={group}
          transaction={selected}
          items={items}
          close={close}
        />
      )}
      <section className="page-section">
        <nav className="filters" aria-label="Transaction type">
          {filters.map((filter) => (
            <Link
              key={filter.kind}
              href={transactionUrl(base, { kind: filter.kind })}
              aria-current={kind === filter.kind ? "page" : undefined}
            >
              {filter.label}
            </Link>
          ))}
        </nav>
        {feed.transactions.length > 0 ? (
          <ul className="panel activity">
            {feed.transactions.map((transaction) => (
              <TransactionLink
                key={`${transaction.kind}-${transaction.id}`}
                transaction={transaction}
                href={transactionUrl(base, {
                  kind,
                  page,
                  open: `${transaction.kind}:${transaction.id}`,
                })}
              />
            ))}
          </ul>
        ) : (
          <p className="panel empty">
            No {kind === "all" ? "transactions" : `${kind}s`} to show.
          </p>
        )}
        {(feed.has_next || page > 1) && (
          <nav aria-label="Transaction pages" className="pagination">
            {page > 1 && (
              <Link
                className="button"
                href={transactionUrl(base, { kind, page: page - 1 })}
              >
                <ArrowLeft size={16} aria-hidden /> Previous
              </Link>
            )}
            <span>Page {page}</span>
            {feed.has_next && (
              <Link
                className="button"
                href={transactionUrl(base, { kind, page: page + 1 })}
              >
                Next <ArrowRight size={16} aria-hidden />
              </Link>
            )}
          </nav>
        )}
      </section>
    </>
  );
}
