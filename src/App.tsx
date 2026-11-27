import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { Upload } from "lucide-react";
import { useEffect, useState } from "react";

import { GifEditor } from "@/components/gif/GifEditor";
import { Header } from "@/components/Header";
import { Queue } from "@/components/Queue";
import { Settings } from "@/components/Settings";
import { api, type ProgressEvent } from "@/lib/api";
import { cn } from "@/lib/utils";
import { useStore } from "@/store";

export default function App() {
  const tab = useStore((s) => s.tab);
  const gifMode = useStore((s) => s.tab === "video" && s.video.mode === "gif");
  const [dragging, setDragging] = useState(false);

  useEffect(() => {
    api
      .toolsStatus()
      .then((text) => useStore.setState({ ffmpeg: { ok: true, text } }))
      .catch((e) => useStore.setState({ ffmpeg: { ok: false, text: String(e) } }));
    useStore.getState().loadOutput();
    // Imports torch, so a few seconds; only the Stems mode waits on it.
    useStore.getState().checkStems();

    const unlisten = [
      listen<ProgressEvent>("job-progress", ({ payload }) => useStore.getState().onProgress(payload)),
      // Tauri, not the DOM, delivers drops: the webview only sees the
      // event, while this gets real filesystem paths.
      getCurrentWebview().onDragDropEvent(({ payload }) => {
        if (payload.type === "enter" || payload.type === "over") setDragging(true);
        else if (payload.type === "leave") setDragging(false);
        else if (payload.type === "drop") {
          setDragging(false);
          const { add, tab } = useStore.getState();
          add(payload.paths, tab === "audio" ? "audio" : undefined);
        }
      }),
    ];
    return () => unlisten.forEach((p) => p.then((f) => f()));
  }, []);

  return (
    <div className="relative flex h-full flex-col bg-bg">
      <Header />
      <main className="flex min-h-0 flex-1 flex-col gap-2 px-2 pb-2 md:flex-row">
        <section className="flex min-h-0 flex-1 flex-col rounded-lg bg-panel">
          {gifMode ? <GifEditor /> : <Queue />}
        </section>
        <aside className="max-h-[55%] shrink-0 overflow-hidden rounded-lg bg-panel md:max-h-none md:w-80">
          <Settings kind={tab} />
        </aside>
      </main>

      <div
        className={cn(
          "pointer-events-none absolute inset-2 flex flex-col items-center justify-center gap-2 rounded-xl bg-bg/85 backdrop-blur-sm transition-opacity duration-150",
          dragging ? "opacity-100" : "opacity-0",
        )}
      >
        <div className="flex size-12 items-center justify-center rounded-xl bg-accent text-accent-fg">
          <Upload className="size-5" />
        </div>
        <p className="text-sm">Drop to add</p>
        <p className="text-xs text-faint">
          {tab === "audio" ? "Videos dropped here are processed for their audio" : "Files are sorted into their tabs"}
        </p>
      </div>
    </div>
  );
}
