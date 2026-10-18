import { Input as BaseInput } from "@base-ui/react/input";

import { cn } from "@/lib/utils";

type InputProps = Omit<BaseInput.Props, "className"> & { className?: string };

export function Input({ className, ...props }: InputProps) {
  return (
    <BaseInput
      className={cn(
        "h-7 w-full rounded-md bg-row px-2 text-xs text-fg tabular-nums outline-none transition-colors placeholder:text-faint focus-visible:ring-2 focus-visible:ring-accent/60 disabled:opacity-40",
        className,
      )}
      {...props}
    />
  );
}
