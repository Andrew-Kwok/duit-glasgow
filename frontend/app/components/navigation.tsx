"use client";

import {
  ArrowLeft,
  ArrowLeftRight,
  LayoutDashboard,
  Users,
} from "lucide-react";
import Link from "next/link";
import { usePathname, useRouter } from "next/navigation";
import type { Group } from "@/lib/ledger";

export function Navigation({
  groups,
}: {
  groups: Pick<Group, "id" | "name" | "archived_at">[];
}) {
  const path = usePathname();
  const router = useRouter();
  const current = groups.find((group) => group.id === path.split("/")[2]);
  const base = current ? `/groups/${current.id}` : "";
  const links = [
    { href: base, label: "Dashboard", Icon: LayoutDashboard },
    {
      href: `${base}/transactions`,
      label: "Transactions",
      Icon: ArrowLeftRight,
    },
    { href: `${base}/participants`, label: "Participants", Icon: Users },
  ];

  return (
    <nav aria-label="Ledger navigation">
      <Link
        className="nav-link"
        href="/groups"
        aria-current={path === "/groups" ? "page" : undefined}
      >
        <ArrowLeft size={17} aria-hidden /> Your groups
      </Link>
      {current && (
        <>
          <label className="group-select">
            Group
            <select
              value={current.id}
              onChange={(event) => router.push(`/groups/${event.target.value}`)}
            >
              {groups.map((group) => (
                <option key={group.id} value={group.id}>
                  {group.name}
                  {group.archived_at ? " (archived)" : ""}
                </option>
              ))}
            </select>
          </label>
          <div className="group-nav">
            {links.map(({ href, label, Icon }) => (
              <Link
                key={href}
                href={href}
                className="nav-link"
                aria-current={path === href ? "page" : undefined}
              >
                <Icon size={17} aria-hidden /> {label}
              </Link>
            ))}
          </div>
        </>
      )}
    </nav>
  );
}
