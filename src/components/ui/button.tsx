import * as React from "react";
import { Slot } from "@radix-ui/react-slot";
import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "@/lib/utils";

const buttonVariants = cva(
  "inline-flex items-center justify-center gap-1.5 whitespace-nowrap rounded-lg text-xs font-semibold transition-all duration-150 cursor-pointer disabled:pointer-events-none disabled:opacity-45 focus-visible:outline-none focus-visible:shadow-[var(--q-focus-ring)] [&_svg]:pointer-events-none [&_svg]:shrink-0",
  {
    variants: {
      variant: {
        default:
          "bg-[var(--q-accent)] text-[var(--q-accent-ink)] shadow-[var(--q-shadow-xs)] hover:bg-[var(--q-accent-hover)] active:scale-[0.985]",
        secondary:
          "bg-[var(--q-bg-surface-subtle)] text-[var(--q-ink-primary)] border border-[var(--q-border)] hover:bg-[var(--q-bg-surface-hover)] hover:border-[var(--q-border-strong)]",
        outline:
          "border border-[var(--q-border-strong)] bg-[var(--q-bg-surface)] text-[var(--q-ink-primary)] shadow-[var(--q-shadow-xs)] hover:bg-[var(--q-bg-surface-subtle)]",
        subtle:
          "border border-[var(--q-border)] bg-[var(--q-bg-surface)] text-[var(--q-ink-secondary)] hover:bg-[var(--q-bg-surface-subtle)] hover:text-[var(--q-ink-primary)] hover:border-[var(--q-border-strong)]",
        ghost:
          "bg-transparent text-[var(--q-ink-secondary)] hover:bg-[var(--q-bg-surface-hover)] hover:text-[var(--q-ink-primary)]",
        destructive:
          "border border-[rgba(220,38,38,0.2)] bg-[var(--q-danger-soft)] text-[var(--q-danger)] hover:bg-[rgba(220,38,38,0.14)]",
      },
      size: {
        default: "h-8 px-3 py-1.5",
        sm: "h-7 rounded-md px-2.5 text-[11px]",
        lg: "h-9 rounded-lg px-4 text-[13px]",
        icon: "h-7 w-7 p-0",
      },
    },
    defaultVariants: {
      variant: "default",
      size: "default",
    },
  },
);

export interface ButtonProps
  extends React.ButtonHTMLAttributes<HTMLButtonElement>,
    VariantProps<typeof buttonVariants> {
  asChild?: boolean;
}

const Button = React.forwardRef<HTMLButtonElement, ButtonProps>(
  ({ className, variant, size, asChild = false, ...props }, ref) => {
    const Comp = asChild ? Slot : "button";
    return <Comp className={cn(buttonVariants({ variant, size, className }))} ref={ref} {...props} />;
  },
);
Button.displayName = "Button";

export { Button, buttonVariants };
