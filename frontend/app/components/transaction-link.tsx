import {
  ArrowDownLeft,
  ArrowRightLeft,
  ChevronRight,
  ReceiptText,
} from "lucide-react";
import Link from "next/link";
import { displayDate, money, type Transaction } from "@/lib/ledger";

export function TransactionLink({
  transaction,
  href,
}: {
  transaction: Transaction;
  href: string;
}) {
  const expense = transaction.kind === "expense";
  return (
    <li>
      <Link href={href} className="activity-row">
        <span className={`activity-icon ${expense ? "expense" : "transfer"}`}>
          {expense ? (
            <ReceiptText size={18} aria-hidden />
          ) : (
            <ArrowRightLeft size={18} aria-hidden />
          )}
        </span>
        <span className="activity-description">
          <strong>{transaction.name}</strong>
          <span>
            {expense
              ? `Paid by ${transaction.sender}`
              : `${transaction.sender} → ${transaction.recipient}`}
          </span>
        </span>
        <span className="activity-date">{displayDate(transaction.date)}</span>
        <span className="activity-amount">
          <strong>{money(transaction.amount, transaction.currency)}</strong>
          {transaction.sent_amount && transaction.sent_currency && (
            <span>
              <ArrowDownLeft size={13} aria-hidden /> Sent{" "}
              {money(transaction.sent_amount, transaction.sent_currency)}
            </span>
          )}
        </span>
        <ChevronRight className="activity-chevron" size={16} aria-hidden />
      </Link>
    </li>
  );
}
