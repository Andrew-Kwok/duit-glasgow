"use client";

import { Plus, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { addExpense, addTransfer } from "@/app/actions";
import { ActionForm } from "@/app/components/action-form";
import type { Participant } from "@/lib/ledger";

type Props = {
  groupId: string;
  participants: Participant[];
  currencies: string[];
};

function DateField() {
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (input.current && !input.current.value) {
      const today = new Date();
      const year = today.getFullYear();
      const month = String(today.getMonth() + 1).padStart(2, "0");
      const day = String(today.getDate()).padStart(2, "0");
      input.current.value = `${year}-${month}-${day}`;
    }
  }, []);
  return (
    <label>
      Date
      <input name="date" type="date" ref={input} required />
    </label>
  );
}

function AmountField({
  label,
  name,
  optional = false,
}: {
  label: string;
  name: string;
  optional?: boolean;
}) {
  return (
    <label>
      {label}
      <input
        name={name}
        inputMode="decimal"
        pattern="[0-9]{1,12}([.][0-9]{1,8})?"
        placeholder="0.00"
        required={!optional}
      />
    </label>
  );
}

function CurrencyField({
  currencies,
  name = "currency",
  label = "Currency",
}: {
  currencies: string[];
  name?: string;
  label?: string;
}) {
  return (
    <label>
      {label}
      <select name={name} required defaultValue={currencies[0] ?? ""}>
        {currencies.map((code) => (
          <option key={code} value={code}>
            {code}
          </option>
        ))}
      </select>
    </label>
  );
}

function PersonField({
  participants,
  name,
  label,
}: {
  participants: Participant[];
  name: string;
  label: string;
}) {
  return (
    <label>
      {label}
      <select name={name} required defaultValue="">
        <option value="" disabled>
          Choose a participant
        </option>
        {participants.map((person) => (
          <option key={person.id} value={person.id}>
            {person.name}
          </option>
        ))}
      </select>
    </label>
  );
}

export function ExpenseForm({ groupId, participants, currencies }: Props) {
  const [items, setItems] = useState([0]);
  const nextItem = useRef(1);

  return (
    <ActionForm
      action={addExpense.bind(null, groupId)}
      submit="Save expense"
      className="editor-form"
    >
      <div className="form-grid">
        <label className="wide">
          Expense name
          <input
            name="name"
            placeholder="e.g. Dinner"
            maxLength={255}
            required
          />
        </label>
        <DateField />
        <CurrencyField currencies={currencies} />
        <PersonField
          participants={participants}
          name="paidBy"
          label="Paid by"
        />
        <label>
          Store <span className="optional">(optional)</span>
          <input name="store" />
        </label>
      </div>
      {items.map((id, index) => (
        <fieldset className="item" key={id}>
          <legend>Item {index + 1}</legend>
          <input type="hidden" name="itemIndex" value={id} />
          <div className="form-grid">
            <label className="wide">
              Item name
              <input name={`item-${id}-name`} maxLength={255} required />
            </label>
            <label>
              Quantity
              <input
                type="number"
                name={`item-${id}-quantity`}
                min="1"
                max="2147483647"
                step="1"
                defaultValue="1"
                required
              />
            </label>
            <AmountField label="Unit price" name={`item-${id}-price`} />
            <AmountField optional label="Tax (%)" name={`item-${id}-tax`} />
          </div>
          <fieldset className="split">
            <legend>Split equally among</legend>
            <div className="split-options">
              {participants.map((person) => (
                <label key={person.id}>
                  <input
                    type="checkbox"
                    name={`item-${id}-participants`}
                    value={person.id}
                    defaultChecked
                  />
                  {person.name}
                </label>
              ))}
            </div>
          </fieldset>
          {items.length > 1 && (
            <button
              type="button"
              className="button subtle"
              onClick={() => setItems(items.filter((item) => item !== id))}
            >
              <X size={15} aria-hidden /> Remove item {index + 1}
            </button>
          )}
        </fieldset>
      ))}
      <button
        type="button"
        className="button"
        onClick={() => {
          const id = nextItem.current++;
          setItems((current) => [...current, id]);
        }}
      >
        <Plus size={17} aria-hidden /> Add line item
      </button>
    </ActionForm>
  );
}

export function TransferForm({ groupId, participants, currencies }: Props) {
  const [converted, setConverted] = useState(false);

  return (
    <ActionForm
      action={addTransfer.bind(null, groupId)}
      submit="Save transfer"
      className="editor-form"
    >
      <div className="form-grid">
        <PersonField participants={participants} name="sender" label="From" />
        <PersonField participants={participants} name="recipient" label="To" />
        <DateField />
        <CurrencyField currencies={currencies} label="Currency sent" />
        <AmountField name="amount" label="Amount sent" />
        <label className="wide checkbox">
          <input
            type="checkbox"
            name="converted"
            checked={converted}
            onChange={(event) => setConverted(event.target.checked)}
          />
          Settle in a different currency
        </label>
        {converted && (
          <>
            <CurrencyField
              currencies={currencies}
              name="settledCurrency"
              label="Settlement currency"
            />
            <AmountField name="settledAmount" label="Amount settled" />
          </>
        )}
        <label className="wide">
          Note <span className="optional">(optional)</span>
          <input name="notes" />
        </label>
      </div>
    </ActionForm>
  );
}
