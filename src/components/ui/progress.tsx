import { Progress as BaseProgress } from "@base-ui/react/progress";

import { cn } from "@/lib/utils";

/** 0..1. Progress is one of the few places accent is spent. */
export function Progress({ value, className }: { value: number; className?: string }) {
  return (
    <BaseProgress.Root value={Math.round(value * 1000) / 10} className={cn("w-full", className)}>
      <BaseProgress.Track className="h-1 w-full overflow-hidden rounded-full bg-raised">
        <BaseProgress.Indicator className="h-full rounded-full bg-accent transition-[width] duration-300 ease-out" />
      </BaseProgress.Track>
    </BaseProgress.Root>
  );
}
