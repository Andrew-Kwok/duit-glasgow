import { Archive, CircleCheck } from "lucide-react";
import type { Group } from "@/lib/ledger";

export function Settled() {
  return (
    <span className="pill green">
      <CircleCheck size={14} aria-hidden /> All settled
    </span>
  );
}

export function Archived() {
  return (
    <span className="pill">
      <Archive size={14} aria-hidden /> Archived
    </span>
  );
}

export function ArchiveNotice({ group }: { group: Group }) {
  if (!group.archived_at) return null;
  return (
    <p className="notice">
      <Archive size={16} aria-hidden /> This group is archived and read-only.
    </p>
  );
}
