import * as React from "react";
import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "@/lib/utils";

const badgeVariants = cva(
  "inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] font-semibold tracking-[0.02em] transition-colors whitespace-nowrap",
  {
    variants: {
      variant: {
        default: "border-transparent bg-[var(--q-accent-soft)] text-[var(--q-accent)]",
        secondary: "border-[var(--q-border)] bg-[var(--q-bg-surface-subtle)] text-[var(--q-ink-secondary)]",
        success: "border-[rgba(5,150,105,0.2)] bg-[var(--q-success-soft)] text-[var(--q-success)]",
        warning: "border-[rgba(217,119,6,0.24)] bg-[var(--q-warning-soft)] text-[var(--q-warning)]",
        destructive: "border-[rgba(220,38,38,0.22)] bg-[var(--q-danger-soft)] text-[var(--q-danger)]",
        info: "border-[rgba(2,132,199,0.2)] bg-[var(--q-info-soft)] text-[var(--q-info)]",
        outline: "border-[var(--q-border-strong)] bg-transparent text-[var(--q-ink-primary)]",
      },
    },
    defaultVariants: {
      variant: "default",
    },
  },
);

export interface BadgeProps extends React.HTMLAttributes<HTMLSpanElement>, VariantProps<typeof badgeVariants> {}

const Badge = React.forwardRef<HTMLSpanElement, BadgeProps>(({ className, variant, ...props }, ref) => (
  <span ref={ref} className={cn(badgeVariants({ variant }), className)} {...props} />
));
Badge.displayName = "Badge";

export { Badge, badgeVariants };
