"use client";

export default function Unavailable({ reset }: { reset: () => void }) {
  return (
    <main className="centered-page">
      <section className="panel error-page">
        <h1>Couldn’t load Duit Glasgow</h1>
        <p className="muted">Try again in a moment.</p>
        <button className="button primary" onClick={reset}>
          Try again
        </button>
      </section>
    </main>
  );
}
