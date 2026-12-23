import * as React from "react";
import { cn } from "@/lib/utils";

export interface TextareaProps extends React.TextareaHTMLAttributes<HTMLTextAreaElement> {}

const Textarea = React.forwardRef<HTMLTextAreaElement, TextareaProps>(({ className, ...props }, ref) => (
  <textarea
    ref={ref}
    className={cn(
      "flex min-h-[72px] w-full rounded-lg border border-[var(--q-border-strong)] bg-[var(--q-bg-surface)] px-3 py-2 text-xs leading-relaxed text-[var(--q-ink-primary)] shadow-[var(--q-shadow-xs)] transition-colors placeholder:text-[var(--q-ink-muted)] focus-visible:outline-none focus-visible:border-[var(--q-accent)] focus-visible:shadow-[var(--q-focus-ring)] disabled:cursor-not-allowed disabled:bg-[var(--q-bg-surface-subtle)] disabled:opacity-60",
      className,
    )}
    {...props}
  />
));
Textarea.displayName = "Textarea";

export { Textarea };
