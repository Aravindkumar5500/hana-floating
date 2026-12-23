import * as React from "react";
import { cn } from "@/lib/utils";

export interface InputProps extends React.InputHTMLAttributes<HTMLInputElement> {}

const Input = React.forwardRef<HTMLInputElement, InputProps>(({ className, type = "text", ...props }, ref) => (
  <input
    type={type}
    ref={ref}
    className={cn(
      "flex h-8 w-full rounded-lg border border-[var(--q-border-strong)] bg-[var(--q-bg-surface)] px-2.5 py-1.5 text-xs text-[var(--q-ink-primary)] shadow-[var(--q-shadow-xs)] transition-colors placeholder:text-[var(--q-ink-muted)] focus-visible:outline-none focus-visible:border-[var(--q-accent)] focus-visible:shadow-[var(--q-focus-ring)] disabled:cursor-not-allowed disabled:bg-[var(--q-bg-surface-subtle)] disabled:opacity-60",
      className,
    )}
    {...props}
  />
));
Input.displayName = "Input";

export { Input };
