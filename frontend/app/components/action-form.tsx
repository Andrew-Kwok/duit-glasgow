"use client";

import { startTransition, useActionState, useEffect, useRef } from "react";
import type { FormEvent, ReactNode } from "react";
import type { FormState } from "@/app/actions";

type Props = {
  action: (state: FormState, data: FormData) => Promise<FormState>;
  children?: ReactNode;
  submit: string;
  className?: string;
  buttonClass?: string;
  resetOnSuccess?: boolean;
};

export function ActionForm({
  action,
  children,
  submit,
  className,
  buttonClass = "button primary",
  resetOnSuccess,
}: Props) {
  const [state, run, pending] = useActionState(action, {});
  const form = useRef<HTMLFormElement>(null);

  useEffect(() => {
    if (resetOnSuccess && state.message) form.current?.reset();
  }, [resetOnSuccess, state]);

  function submitForm(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (pending) return;
    const data = new FormData(event.currentTarget);
    startTransition(() => run(data));
  }

  return (
    <form action={run} onSubmit={submitForm} ref={form} className={className}>
      {children}
      {state.error && (
        <p role="alert" className="form-error">
          {state.error}
        </p>
      )}
      {state.message && (
        <p role="status" className="form-success">
          {state.message}
        </p>
      )}
      <button type="submit" className={buttonClass} disabled={pending}>
        {pending ? "Please wait…" : submit}
      </button>
    </form>
  );
}
