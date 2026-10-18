import { Menu } from "@base-ui/react/menu";
import { Check } from "lucide-react";
import type { ReactNode } from "react";

import { cn } from "@/lib/utils";

// shadcn/ui dropdown-menu on Base UI, cut down to what recast uses:
// trigger, popup, plain items, radio items, separator. Raised surface on a
// shadow instead of a border; accent only on the selected radio's tick.

export const DropdownMenu = Menu.Root;
export const DropdownMenuRadioGroup = Menu.RadioGroup;

export function DropdownMenuTrigger({ className, ...props }: Omit<Menu.Trigger.Props, "className"> & { className?: string }) {
  return <Menu.Trigger className={className} {...props} />;
}

export function DropdownMenuContent({ children, className, align = "end" }: { children: ReactNode; className?: string; align?: "start" | "end" }) {
  return (
    <Menu.Portal>
      <Menu.Positioner sideOffset={6} align={align} className="z-50 outline-none">
        <Menu.Popup
          className={cn(
            "w-72 max-w-[calc(100vw-1.5rem)] origin-[var(--transform-origin)] rounded-lg bg-raised p-1 text-fg shadow-xl shadow-black/30 outline-none transition-[opacity,transform] duration-150 data-[ending-style]:scale-95 data-[ending-style]:opacity-0 data-[starting-style]:scale-95 data-[starting-style]:opacity-0",
            className,
          )}
        >
          {children}
        </Menu.Popup>
      </Menu.Positioner>
    </Menu.Portal>
  );
}

const item =
  "flex cursor-default select-none items-center gap-2 rounded-md px-2 py-1.5 text-xs outline-none data-[highlighted]:bg-row data-[disabled]:opacity-40 [&_svg]:size-3.5 [&_svg]:shrink-0";

export function DropdownMenuItem({ className, ...props }: Omit<Menu.Item.Props, "className"> & { className?: string }) {
  return <Menu.Item className={cn(item, className)} {...props} />;
}

export function DropdownMenuRadioItem({ children, className, ...props }: Omit<Menu.RadioItem.Props, "className"> & { className?: string }) {
  return (
    <Menu.RadioItem className={cn(item, "pl-7 relative", className)} {...props}>
      <Menu.RadioItemIndicator className="absolute left-2 flex items-center text-accent">
        <Check />
      </Menu.RadioItemIndicator>
      {children}
    </Menu.RadioItem>
  );
}

export function DropdownMenuSeparator() {
  // Spacing, not a rule: no divider lines anywhere in recast.
  return <Menu.Separator className="my-1" />;
}
