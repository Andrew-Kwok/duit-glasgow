import Image from "next/image";
import { signIn } from "@/app/actions";
import { ActionForm } from "@/app/components/action-form";
import { Brand } from "@/app/components/brand";

export const metadata = { title: "Sign in" };

export default function SignInPage() {
  return (
    <main className="centered-page sign-in-page">
      <div className="sign-in-backdrop" aria-hidden="true">
        <Image
          src="/glasgow-w2024.JPG"
          alt=""
          fill
          sizes="(max-width: 900px) 100vw, 74vw"
          loading="eager"
          fetchPriority="high"
        />
      </div>
      <section className="panel login-panel">
        <Brand />
        <header>
          <h1>Sign in</h1>
          <p className="muted">Open your shared expense ledgers.</p>
        </header>
        <ActionForm action={signIn} submit="Sign in" className="login-form">
          <label>
            Username
            <input
              name="username"
              autoComplete="username"
              maxLength={64}
              required
            />
          </label>
          <label>
            Password
            <input
              name="password"
              type="password"
              autoComplete="current-password"
              maxLength={1024}
              required
            />
          </label>
        </ActionForm>
      </section>
    </main>
  );
}
