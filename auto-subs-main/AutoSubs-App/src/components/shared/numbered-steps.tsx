import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

/** Things to do in another program, in order. */
export function NumberedSteps({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <ol className={cn("flex flex-col gap-3 text-start text-[14px] leading-relaxed text-muted-foreground", className)}>
      {children}
    </ol>
  );
}

export function NumberedStep({ number, children }: { number: number; children: ReactNode }) {
  return (
    <li className="flex items-start gap-3">
      <span aria-hidden="true" className="mt-px flex size-[22px] shrink-0 items-center justify-center rounded-full bg-muted font-mono text-[11px] text-foreground">
        {number}
      </span>
      <span className="min-w-0 flex-1">{children}</span>
    </li>
  );
}
