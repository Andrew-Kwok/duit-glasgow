import { ArrowUpRight, FolderOpen, Plus } from "lucide-react";
import Link from "next/link";
import { createGroup } from "@/app/actions";
import { ActionForm } from "@/app/components/action-form";
import { Archived, Settled } from "@/app/components/status";
import { groups, role } from "@/lib/api";
import type { Group } from "@/lib/ledger";

export const metadata = { title: "Your groups" };

function GroupCards({ ledgers }: { ledgers: Group[] }) {
  return (
    <div className="group-grid">
      {ledgers.map((group) => (
        <Link
          key={group.id}
          className="panel group-card"
          href={`/groups/${group.id}`}
        >
          <span className="group-icon">
            <FolderOpen aria-hidden size={21} />
          </span>
          <ArrowUpRight className="group-arrow" size={19} aria-hidden />
          <h3>{group.name}</h3>
          <div className="badges">
            {group.archived_at && <Archived />}
            {group.all_settled && <Settled />}
          </div>
        </Link>
      ))}
    </div>
  );
}

export default async function GroupsPage() {
  const [ledgers, viewer] = await Promise.all([groups(), role()]);
  const active = ledgers.filter((group) => !group.archived_at);
  const archived = ledgers.filter((group) => group.archived_at);

  return (
    <>
      <header className="page-header">
        <div>
          <h1>Your groups</h1>
          <p>
            Each group has its own participants, transactions, and balances.
          </p>
        </div>
        {viewer === "admin" && (
          <a href="#new-group" className="button primary">
            <Plus size={17} aria-hidden /> New group
          </a>
        )}
      </header>
      <section className="page-section">
        <h2>Active groups</h2>
        {active.length ? (
          <GroupCards ledgers={active} />
        ) : (
          <p className="panel empty">No active groups yet.</p>
        )}
      </section>
      {archived.length > 0 && (
        <section className="page-section">
          <h2>Archived groups</h2>
          <GroupCards ledgers={archived} />
        </section>
      )}
      {viewer === "admin" && (
        <section className="panel editor" id="new-group">
          <h2>Create a group</h2>
          <ActionForm
            action={createGroup}
            submit="Create group"
            className="editor-form"
          >
            <label>
              Group name
              <input
                name="name"
                placeholder="e.g. Japan trip"
                required
                maxLength={255}
              />
            </label>
          </ActionForm>
        </section>
      )}
    </>
  );
}
