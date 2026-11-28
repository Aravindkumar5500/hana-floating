import { useEffect, useState } from "react";
import {
  createUserWithEmailAndPassword,
  signInWithEmailAndPassword,
  signOut as firebaseSignOut,
  onAuthStateChanged,
  type User,
} from "firebase/auth";
import { auth } from "./firebase";

export interface AuthState {
  user: User | null;
  loading: boolean;
  error: string | null;
}

export function useAuth() {
  const [user, setUser] = useState<User | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    // Listen for authentication state changes (sign in, sign out, token refresh)
    const unsubscribe = onAuthStateChanged(
      auth,
      (currentUser) => {
        setUser(currentUser);
        setLoading(false);
      },
      (err) => {
        setError(err.message);
        setLoading(false);
      }
    );

    return () => unsubscribe();
  }, []);

  const signIn = async (email: string, pass: string) => {
    setError(null);
    try {
      const userCredential = await signInWithEmailAndPassword(auth, email, pass);
      return userCredential.user;
    } catch (err: unknown) {
      const msg = err instanceof Error ? getFriendlyAuthError(err.message) : "Failed to sign in";
      setError(msg);
      throw err;
    }
  };

  const signUp = async (email: string, pass: string) => {
    setError(null);
    try {
      const userCredential = await createUserWithEmailAndPassword(auth, email, pass);
      return userCredential.user;
    } catch (err: unknown) {
      const msg = err instanceof Error ? getFriendlyAuthError(err.message) : "Failed to sign up";
      setError(msg);
      throw err;
    }
  };

  const logout = async () => {
    setError(null);
    try {
      await firebaseSignOut(auth);
    } catch (err: unknown) {
      const msg = err instanceof Error ? err.message : "Failed to sign out";
      setError(msg);
      throw err;
    }
  };

  return {
    user,
    loading,
    error,
    signIn,
    signUp,
    logout,
    clearError: () => setError(null),
  };
}

function getFriendlyAuthError(rawMessage: string): string {
  if (rawMessage.includes("auth/invalid-credential") || rawMessage.includes("auth/wrong-password") || rawMessage.includes("auth/user-not-found")) {
    return "Invalid email or password";
  }
  if (rawMessage.includes("auth/email-already-in-use")) {
    return "This email is already registered";
  }
  if (rawMessage.includes("auth/weak-password")) {
    return "Password should be at least 6 characters";
  }
  if (rawMessage.includes("auth/invalid-email")) {
    return "Please enter a valid email address";
  }
  if (rawMessage.includes("auth/operation-not-allowed")) {
    return "Email/Password sign-in is not enabled in Firebase Console";
  }
  return rawMessage;
}

