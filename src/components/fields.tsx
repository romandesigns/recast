import { type ReactNode, useEffect, useState } from "react";

import { Input } from "@/components/ui/input";

export function Field({ label, hint, children }: { label: string; hint?: ReactNode; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-1.5 pt-4">
      <span className="text-xs font-medium text-dim">{label}</span>
      {children}
      {hint && <p className="text-[11px] leading-relaxed text-faint">{hint}</p>}
    </div>
  );
}

/** Holds the text being typed so the field can be emptied mid-edit; only a
 *  valid number (within min..max) reaches the store, and leaving the field
 *  restores it. */
export function LimitInput({
  value,
  onChange,
  disabled,
  min = 1,
  max = Infinity,
  className = "pr-7",
  "aria-label": ariaLabel = "Custom size limit in MB",
}: {
  value: number;
  onChange: (n: number) => void;
  disabled: boolean;
  min?: number;
  max?: number;
  className?: string;
  "aria-label"?: string;
}) {
  const [draft, setDraft] = useState(String(value));
  useEffect(() => setDraft(String(value)), [value]);
  return (
    <Input
      aria-label={ariaLabel}
      inputMode="decimal"
      value={draft}
      disabled={disabled}
      onChange={(e) => {
        const text = e.target.value.replace(/[^\d.]/g, "");
        setDraft(text);
        const n = Number(text);
        if (text !== "" && n >= min && n <= max) onChange(n);
      }}
      onBlur={() => setDraft(String(value))}
      className={className}
    />
  );
}
