import { open } from "@tauri-apps/plugin-dialog";
import { openPath } from "@tauri-apps/plugin-opener";
import { AudioLines, ChevronDown, Film, FolderOpen, FolderOutput, ImageIcon } from "lucide-react";

import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Segmented } from "@/components/ui/segmented";
import { basename, cn } from "@/lib/utils";
import { type Kind, useStore } from "@/store";

export function Header() {
  const tab = useStore((s) => s.tab);
  const setTab = useStore((s) => s.setTab);
  const items = useStore((s) => s.items);
  const running = useStore((s) => s.running);
  const outDir = useStore((s) => s.outDir);
  const defaultDir = useStore((s) => s.defaultDir);
  const setOutput = useStore((s) => s.setOutput);
  const ffmpeg = useStore((s) => s.ffmpeg);

  const count = (k: Kind) => items.filter((i) => i.kind === k).length;
  const mode = outDir === null ? "beside" : outDir === defaultDir ? "default" : "folder";
  const busy = running.image || running.video || running.audio;

  const pickFolder = async () => {
    const dir = await open({ directory: true, title: "Save converted files to" });
    if (typeof dir === "string") setOutput("folder", dir);
  };

  // Labels collapse to icons on narrow windows so three tabs still fit.
  const tabLabel = (k: Kind, label: string, Icon: typeof Film) => (
    <>
      <Icon />
      <span className="hidden sm:inline">{label}</span>
      {count(k) > 0 && <span className="tabular-nums text-faint">{count(k)}</span>}
      {/* The accent dot marks a tab with work in progress while you look at the other one. */}
      <span className={cn("size-1.5 rounded-full bg-accent transition-opacity", running[k] ? "opacity-100" : "opacity-0")} />
    </>
  );

  return (
    <header className="flex h-11 shrink-0 items-center gap-2 px-3">
      <span className="mr-1 text-sm font-semibold tracking-tight">recast</span>
      <Segmented
        aria-label="Media type"
        value={tab}
        onChange={setTab}
        options={[
          { value: "image", label: tabLabel("image", "Images", ImageIcon) },
          { value: "video", label: tabLabel("video", "Video", Film) },
          { value: "audio", label: tabLabel("audio", "Audio", AudioLines) },
        ]}
      />
      <div className="flex-1" />
      {ffmpeg && !ffmpeg.ok && (
        <span title={ffmpeg.text} className="fade-in truncate rounded-md bg-row px-2 py-1 text-xs text-danger">
          ffmpeg not found
        </span>
      )}
      <DropdownMenu>
        <DropdownMenuTrigger
          disabled={busy}
          title={outDir ? `Saving to ${outDir}` : "Saving next to the originals"}
          className="inline-flex h-7 min-w-0 items-center gap-1.5 rounded-md px-2.5 text-xs text-dim outline-none transition-colors hover:bg-row hover:text-fg focus-visible:ring-2 focus-visible:ring-accent/60 disabled:opacity-40 data-[popup-open]:bg-row data-[popup-open]:text-fg [&_svg]:size-4 [&_svg]:shrink-0"
        >
          <FolderOutput />
          <span className="hidden max-w-48 truncate sm:inline">{outDir ? basename(outDir) : "Next to originals"}</span>
          <ChevronDown className="!size-3 text-faint" />
        </DropdownMenuTrigger>
        <DropdownMenuContent>
          <DropdownMenuRadioGroup value={mode}>
            <DropdownMenuRadioItem value="default" onClick={() => setOutput("default")}>
              <span className="flex min-w-0 flex-col">
                <span>recast folder</span>
                <span className="truncate text-[11px] text-faint" title={defaultDir ?? ""}>{defaultDir}</span>
              </span>
            </DropdownMenuRadioItem>
            <DropdownMenuRadioItem value="beside" onClick={() => setOutput("beside")}>
              Next to the originals
            </DropdownMenuRadioItem>
            <DropdownMenuRadioItem value="folder" onClick={pickFolder}>
              <span className="flex min-w-0 flex-col">
                <span>{mode === "folder" ? "Other folder" : "Choose a folder…"}</span>
                {mode === "folder" && <span className="truncate text-[11px] text-faint" title={outDir ?? ""}>{outDir}</span>}
              </span>
            </DropdownMenuRadioItem>
          </DropdownMenuRadioGroup>
          {mode === "folder" && <DropdownMenuItem onClick={pickFolder} className="pl-7">Change folder…</DropdownMenuItem>}
          {outDir && (
            <>
              <DropdownMenuSeparator />
              <DropdownMenuItem onClick={() => openPath(outDir)}>
                <FolderOpen />
                Open {basename(outDir)}
              </DropdownMenuItem>
            </>
          )}
        </DropdownMenuContent>
      </DropdownMenu>
    </header>
  );
}
