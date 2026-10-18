import { open } from "@tauri-apps/plugin-dialog";
import { ImageIcon, ListOrdered, Trash2, Undo2 } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { TAG_FIELDS, type TagField } from "@/lib/api";
import { basename, cn } from "@/lib/utils";
import { useStore } from "@/store";

const LABELS: Record<TagField, string> = {
  title: "Title",
  artist: "Artist",
  album: "Album",
  albumArtist: "Album artist",
  genre: "Genre",
  year: "Year",
  track: "Track",
  trackTotal: "of",
  disc: "Disc",
  composer: "Composer",
  comment: "Comment",
};

/** Fields laid out two to a row; the rest take the full width. */
const PAIRS: TagField[][] = [["title"], ["artist"], ["album"], ["albumArtist"], ["genre", "year"], ["track", "trackTotal", "disc"], ["composer"], ["comment"]];

const MIXED = Symbol("mixed");

/** lofty TagType → the name people know it by. */
const TAG_NAMES: Record<string, string> = {
  Id3v2: "ID3v2",
  Id3v1: "ID3v1",
  VorbisComments: "Vorbis comments",
  Mp4Ilst: "MP4 tags",
  Ape: "APE",
  RiffInfo: "RIFF INFO",
  AiffText: "AIFF text",
};

export function TagEditor({ disabled }: { disabled: boolean }) {
  const items = useStore((s) => s.items);
  const selected = useStore((s) => s.selected);
  const draft = useStore((s) => s.tagDraft);
  const editTag = useStore((s) => s.editTag);
  const numberTracks = useStore((s) => s.numberTracks);
  const rows = items.filter((i) => selected.includes(i.id) && i.tags);

  if (rows.length === 0) {
    return (
      <p className="pt-4 text-xs leading-relaxed text-faint">
        Select songs in the list to edit their tags. With several selected, a field you change is written to all of them, and fields
        you leave alone keep each song's own value.
      </p>
    );
  }

  /** The value shared by every selected song, or MIXED. */
  const shared = (f: TagField): string | typeof MIXED => {
    const values = new Set(rows.map((r) => r.tags!.fields[f] ?? ""));
    return values.size === 1 ? [...values][0] : MIXED;
  };
  const covers = new Set(rows.map((r) => r.tags!.cover ?? ""));
  const sharedCover = covers.size === 1 ? [...covers][0] : MIXED;
  const coverShown =
    draft.cover?.action === "remove" ? "" : draft.cover?.action === "set" ? null /* new file, no preview data */ : sharedCover;

  const field = (f: TagField) => {
    const current = shared(f);
    const edited = f in draft.fields;
    const value = edited ? draft.fields[f]! : current === MIXED ? "" : current;
    const numeric = f === "year" || f === "track" || f === "trackTotal" || f === "disc";
    return (
      <label key={f} className="flex min-w-0 flex-1 flex-col gap-1">
        <span className={cn("text-[11px]", edited ? "text-fg" : "text-dim")}>
          {LABELS[f]}
          {edited && " •"}
        </span>
        <Input
          value={value}
          inputMode={numeric ? "numeric" : undefined}
          placeholder={current === MIXED && !edited ? "Multiple values" : ""}
          disabled={disabled}
          onChange={(e) => editTag({ fields: { [f]: e.target.value } })}
        />
      </label>
    );
  };

  const pickCover = async () => {
    const path = await open({ title: "Cover image", filters: [{ name: "Images", extensions: ["jpg", "jpeg", "png"] }] });
    if (typeof path === "string") editTag({ cover: { action: "set", path } });
  };

  const dirty = Object.keys(draft.fields).length > 0 || draft.cover !== null;

  return (
    <div className="flex flex-col gap-3 pt-4">
      <div className="flex items-center gap-3">
        <div className="flex size-16 shrink-0 items-center justify-center overflow-hidden rounded-md bg-row text-faint">
          {coverShown === MIXED ? (
            <span className="px-1 text-center text-[10px] leading-tight">Different covers</span>
          ) : coverShown ? (
            <img src={coverShown} alt="Cover" className="size-full object-cover" />
          ) : draft.cover?.action === "set" ? (
            <span className="px-1 text-center text-[10px] leading-tight text-fg">{basename(draft.cover.path)}</span>
          ) : (
            <ImageIcon className="size-5" />
          )}
        </div>
        <div className="flex min-w-0 flex-col gap-1.5">
          <span className="text-xs text-dim">
            {rows.length === 1 ? rows[0].name : `${rows.length} songs selected`}
            <span className="text-faint"> · {[...new Set(rows.map((r) => TAG_NAMES[r.tags!.tagType] ?? r.tags!.tagType))].join(", ")}</span>
          </span>
          <div className="flex gap-1">
            <Button size="sm" onClick={pickCover} disabled={disabled}>
              <ImageIcon />
              Cover…
            </Button>
            <Button variant="ghost" size="sm" onClick={() => editTag({ cover: { action: "remove" } })} disabled={disabled || sharedCover === ""}>
              <Trash2 />
              Remove
            </Button>
          </div>
        </div>
      </div>

      {PAIRS.map((group) => (
        <div key={group.join()} className="flex gap-2">
          {group.map(field)}
        </div>
      ))}

      <div className="flex flex-wrap gap-1">
        {rows.length > 1 && (
          <Button variant="ghost" size="sm" onClick={numberTracks} disabled={disabled} title="Track 1, 2, 3… in the list's order">
            <ListOrdered />
            Number tracks in list order
          </Button>
        )}
        {dirty && (
          <Button variant="ghost" size="sm" onClick={() => useStore.setState({ tagDraft: { fields: {}, cover: null } })} disabled={disabled}>
            <Undo2 />
            Discard changes
          </Button>
        )}
      </div>
    </div>
  );
}

// Keep TAG_FIELDS and the layout in step: every field must appear once.
if (import.meta.env.DEV && PAIRS.flat().length !== TAG_FIELDS.length) console.warn("TagEditor layout is missing a field");
