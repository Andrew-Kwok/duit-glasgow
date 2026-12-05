import Link from "next/link";
import type { ReactNode } from "react";
import { signOut } from "@/app/actions";
import { ActionForm } from "@/app/components/action-form";
import { Brand } from "@/app/components/brand";
import { Navigation } from "@/app/components/navigation";
import { groups, role } from "@/lib/api";

export default async function GroupsLayout({
  children,
}: {
  children: ReactNode;
}) {
  const [viewer, ledgers] = await Promise.all([role(), groups()]);

  return (
    <div className="shell">
      <a href="#main" className="skip-link">
        Skip to content
      </a>
      <aside className="sidebar">
        <Link className="brand-link" href="/groups">
          <Brand />
        </Link>
        <Navigation
          groups={ledgers.map(({ id, name, archived_at }) => ({
            id,
            name,
            archived_at,
          }))}
        />
        <div className="account">
          <span>{viewer === "admin" ? "Admin" : "Shared user"}</span>
          <ActionForm
            action={signOut}
            submit="Sign out"
            buttonClass="signout"
          />
        </div>
      </aside>
      <main id="main" className="content">
        {children}
      </main>
    </div>
  );
}
