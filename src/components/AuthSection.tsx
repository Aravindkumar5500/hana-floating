import { useState } from "react";
import { useAuth } from "../lib/useAuth";

export function AuthSection() {
  const { user, loading, error, signIn, signUp, logout, clearError } = useAuth();
  const [isRegistering, setIsRegistering] = useState(false);
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [submitting, setSubmitting] = useState(false);

  if (loading) {
    return <div className="auth-status">Checking auth state…</div>;
  }

  if (user) {
    return (
      <div className="auth-box">
        <div className="auth-user-info">
          <span className="auth-badge">Signed in</span>
          <span className="auth-email" title={user.email ?? user.uid}>
            {user.email ?? "Anonymous User"}
          </span>
        </div>
        <button
          className="auth-btn secondary"
          onClick={() => void logout()}
          disabled={submitting}
        >
          Sign Out
        </button>
      </div>
    );
  }

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!email || !password) return;
    setSubmitting(true);
    try {
      if (isRegistering) {
        await signUp(email, password);
      } else {
        await signIn(email, password);
      }
      setEmail("");
      setPassword("");
    } catch {
      // Error handled by useAuth
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="auth-box">
      <div className="auth-toggle-row">
        <b>{isRegistering ? "Create Account" : "Sign In"}</b>
        <button
          type="button"
          className="auth-link-btn"
          onClick={() => {
            setIsRegistering(!isRegistering);
            clearError();
          }}
        >
          {isRegistering ? "Existing account?" : "Need account?"}
        </button>
      </div>

      <form onSubmit={handleSubmit} className="auth-form">
        <input
          type="email"
          placeholder="Email address"
          value={email}
          onChange={(e) => setEmail(e.target.value)}
          required
          autoComplete="email"
          className="auth-input"
        />
        <input
          type="password"
          placeholder="Password (6+ chars)"
          value={password}
          onChange={(e) => setPassword(e.target.value)}
          required
          autoComplete={isRegistering ? "new-password" : "current-password"}
          className="auth-input"
        />

        {error && <div className="auth-error">{error}</div>}

        <button
          type="submit"
          className="auth-btn primary"
          disabled={submitting || !email || !password}
        >
          {submitting ? "Processing…" : isRegistering ? "Create Account" : "Sign In"}
        </button>
      </form>
    </div>
  );
}

