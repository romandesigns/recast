import { Slider as BaseSlider } from "@base-ui/react/slider";

import { cn } from "@/lib/utils";

export function Slider({
  value,
  onChange,
  min = 0,
  max = 100,
  step = 1,
  disabled,
  className,
  "aria-label": ariaLabel,
}: {
  value: number;
  onChange: (value: number) => void;
  min?: number;
  max?: number;
  step?: number;
  disabled?: boolean;
  className?: string;
  "aria-label"?: string;
}) {
  return (
    <BaseSlider.Root
      value={value}
      onValueChange={(v) => onChange(v as number)}
      min={min}
      max={max}
      step={step}
      disabled={disabled}
      className={cn("w-full data-[disabled]:opacity-40", className)}
    >
      <BaseSlider.Control className="flex h-5 w-full touch-none select-none items-center">
        <BaseSlider.Track className="relative h-1 w-full rounded-full bg-raised">
          <BaseSlider.Indicator className="rounded-full bg-dim" />
          <BaseSlider.Thumb
            aria-label={ariaLabel}
            className="size-3.5 rounded-full bg-fg shadow-sm outline-none transition-transform duration-150 hover:scale-110 focus-visible:ring-2 focus-visible:ring-accent/60"
          />
        </BaseSlider.Track>
      </BaseSlider.Control>
    </BaseSlider.Root>
  );
}
