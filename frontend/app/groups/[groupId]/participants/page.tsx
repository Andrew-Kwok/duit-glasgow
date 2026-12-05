import { addParticipant } from "@/app/actions";
import { ActionForm } from "@/app/components/action-form";
import { ArchiveNotice } from "@/app/components/status";
import { getGroup, read, role } from "@/lib/api";
import { money, type Participant, type Spending } from "@/lib/ledger";

export const metadata = { title: "Participants" };

export default async function ParticipantsPage({
  params,
}: {
  params: Promise<{ groupId: string }>;
}) {
  const { groupId } = await params;
  const group = await getGroup(groupId);
  const apiPath = `/api/groups/${group.id}`;
  const [participants, spending, viewer] = await Promise.all([
    read<Participant[]>(`${apiPath}/participants`),
    read<Spending[]>(`${apiPath}/spending`),
    role(),
  ]);
  const spendingByPerson = Map.groupBy(spending, (row) => row.participant_id);

  return (
    <>
      <header className="page-header">
        <div>
          <h1>Participants</h1>
          <p>{group.name}</p>
        </div>
      </header>
      <ArchiveNotice group={group} />
      <section className="page-section">
        {participants.length ? (
          <div className="panel table-panel">
            <table>
              <thead>
                <tr>
                  <th scope="col">Name</th>
                  <th scope="col">Total spend</th>
                </tr>
              </thead>
              <tbody>
                {participants.map((participant) => (
                  <tr key={participant.id}>
                    <th scope="row">{participant.name}</th>
                    <td>
                      <div className="badges">
                        {spendingByPerson
                          .get(participant.id)
                          ?.map(({ amount, currency }) => (
                            <span className="money-chip" key={currency}>
                              {money(amount, currency)}
                            </span>
                          )) ?? <span className="muted">—</span>}
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ) : (
          <p className="panel empty">No participants yet.</p>
        )}
      </section>
      {viewer === "admin" && !group.archived_at && (
        <section className="panel editor">
          <h2>Add a participant</h2>
          <ActionForm
            className="editor-form"
            action={addParticipant.bind(null, group.id)}
            submit="Add participant"
            resetOnSuccess
          >
            <label>
              Name
              <input name="name" required maxLength={255} />
            </label>
          </ActionForm>
        </section>
      )}
    </>
  );
}
