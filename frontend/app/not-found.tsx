import Link from "next/link";

export default function NotFound() {
  return (
    <main className="centered-page">
      <section className="panel error-page">
        <h1>Page not found</h1>
        <Link className="button primary" href="/groups">
          Go to your groups
        </Link>
      </section>
    </main>
  );
}
