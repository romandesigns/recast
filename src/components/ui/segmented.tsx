import { Toggle } from "@base-ui/react/toggle";
import { ToggleGroup } from "@base-ui/react/toggle-group";
import type { ReactNode } from "react";

import { cn } from "@/lib/utils";

// Segmented control (shadcn ToggleGroup on Base UI): a row-tone track with
// the selected option one surface step lighter. No accent, no borders.
export interface SegmentOption<T extends string> {
  value: T;
  label: ReactNode;
  title?: string;
}

export function Segmented<T extends string>({
  value,
  onChange,
  options,
  disabled,
  className,
  itemClassName,
  "aria-label": ariaLabel,
}: {
  value: T;
  onChange: (value: T) => void;
  options: SegmentOption<T>[];
  disabled?: boolean;
  className?: string;
  itemClassName?: string;
  "aria-label"?: string;
}) {
  return (
    <ToggleGroup
      value={[value]}
      // Clicking the pressed segment would deselect it; a segmented
      // control always has exactly one value, so ignore the empty case.
      onValueChange={(next) => next[0] && onChange(next[0] as T)}
      disabled={disabled}
      aria-label={ariaLabel}
      className={cn("inline-flex gap-0.5 rounded-md bg-row p-0.5", className)}
    >
      {options.map((o) => (
        <Toggle
          key={o.value}
          value={o.value}
          title={o.title}
          className={cn(
            "inline-flex h-7 select-none items-center justify-center gap-1.5 whitespace-nowrap rounded-[5px] px-2.5 text-xs text-dim outline-none transition-colors duration-150 hover:text-fg focus-visible:ring-2 focus-visible:ring-accent/60 disabled:opacity-40 data-[pressed]:bg-raised data-[pressed]:text-fg [&_svg]:size-3.5",
            itemClassName,
          )}
        >
          {o.label}
        </Toggle>
      ))}
    </ToggleGroup>
  );
}
