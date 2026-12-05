import { Wallet } from "lucide-react";

export function Brand() {
  return (
    <span className="brand">
      <span className="brand-mark">
        <Wallet size={19} aria-hidden />
      </span>
      Duit Glasgow
    </span>
  );
}
