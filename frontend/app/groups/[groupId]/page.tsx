import {
  Archive,
  ArrowLeftRight,
  ArrowRight,
  Plus,
  Settings,
} from "lucide-react";
import Link from "next/link";
import { archiveGroup, removeGroup } from "@/app/actions";
import { ActionForm } from "@/app/components/action-form";
import { ArchiveNotice, Archived, Settled } from "@/app/components/status";
import { TransactionLink } from "@/app/components/transaction-link";
import { getGroup, read, role } from "@/lib/api";
import {
  money,
  type Balances,
  type Group,
  type Participant,
  type TransactionPage,
} from "@/lib/ledger";

export const metadata = { title: "Dashboard" };

function GroupSettings({ group }: { group: Group }) {
  return (
    <details className="panel settings">
      <summary>
        <Settings size={17} aria-hidden /> Group settings
      </summary>
      <div className="settings-body">
        {group.archived_at ? (
          <>
            <ActionForm
              action={archiveGroup.bind(null, group.id, false)}
              submit="Unarchive group"
              buttonClass="button"
            />
            <hr />
            <h3>Delete group</h3>
            <p className="muted">
              Permanently delete this group, its participants, and its
              transactions.
            </p>
            <ActionForm
              className="editor-form"
              action={removeGroup.bind(null, group.id)}
              submit="Delete group"
              buttonClass="button danger"
            >
              <label>
                Type “{group.name}” to confirm
                <input name="name" required autoComplete="off" />
              </label>
            </ActionForm>
          </>
        ) : (
          <>
            <p className="muted">
              Archiving makes this group read-only. You can unarchive it later.
            </p>
            <ActionForm
              action={archiveGroup.bind(null, group.id, true)}
              submit="Archive group"
              buttonClass="button"
            />
          </>
        )}
      </div>
    </details>
  );
}

function BalancePanels({
  balances,
  participants,
}: {
  balances: Balances;
  participants: Participant[];
}) {
  const byCurrency = Map.groupBy(
    balances.balances,
    (balance) => balance.currency,
  );
  const byId = new Map(
    participants.map((participant) => [participant.id, participant.name]),
  );

  if (!byCurrency.size)
    return (
      <p className="panel empty">
        Balances will appear after the first transaction.
      </p>
    );

  return (
    <div className="balance-grid">
      {Array.from(byCurrency, ([currency, entries]) => (
        <section key={currency} className="panel balance-panel">
          <h3>{currency}</h3>
          <ul>
            {entries.map(({ participant_id, balance }) => {
              const amount = Number(balance);
              return (
                <li key={participant_id}>
                  <span>{byId.get(participant_id)}</span>
                  <span
                    className={
                      amount >= 0.01
                        ? "credit"
                        : amount <= -0.01
                          ? "debit"
                          : "muted"
                    }
                  >
                    {amount >= 0.01 && "+"}
                    {money(balance, currency)}
                  </span>
                </li>
              );
            })}
          </ul>
        </section>
      ))}
    </div>
  );
}

export default async function Dashboard({
  params,
}: {
  params: Promise<{ groupId: string }>;
}) {
  const { groupId } = await params;
  const group = await getGroup(groupId);
  const base = `/groups/${group.id}`;
  const [balances, participants, activity, viewer] = await Promise.all([
    read<Balances>(`/api${base}/balances`),
    read<Participant[]>(`/api${base}/participants`),
    read<TransactionPage>(`/api${base}/transactions?limit=4`),
    role(),
  ]);

  return (
    <>
      <header className="page-header">
        <div>
          <div className="title-row">
            <h1>{group.name}</h1>
            {group.archived_at && <Archived />}
          </div>
          <p>
            {participants.length}{" "}
            {participants.length === 1 ? "participant" : "participants"}
          </p>
        </div>
        {!group.archived_at && (
          <div className="actions">
            <Link className="button" href={`${base}/transactions?new=transfer`}>
              <ArrowLeftRight size={16} aria-hidden /> Record transfer
            </Link>
            <Link
              className="button primary"
              href={`${base}/transactions?new=expense`}
            >
              <Plus size={18} aria-hidden /> Add expense
            </Link>
          </div>
        )}
      </header>
      <ArchiveNotice group={group} />
      <section className="page-section">
        <div className="section-heading">
          <h2>Balances</h2>
          {balances.all_settled && <Settled />}
        </div>
        <BalancePanels balances={balances} participants={participants} />
      </section>
      <section className="page-section">
        <div className="section-heading">
          <h2>Recent activity</h2>
          <Link className="text-link" href={`${base}/transactions`}>
            View all <ArrowRight size={15} aria-hidden />
          </Link>
        </div>
        {activity.transactions.length ? (
          <ul className="panel activity">
            {activity.transactions.map((transaction) => (
              <TransactionLink
                key={`${transaction.kind}-${transaction.id}`}
                transaction={transaction}
                href={`${base}/transactions?open=${transaction.kind}:${transaction.id}`}
              />
            ))}
          </ul>
        ) : (
          <p className="panel empty">No transactions yet.</p>
        )}
      </section>
      {viewer === "admin" && <GroupSettings group={group} />}
    </>
  );
}
