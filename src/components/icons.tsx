import type { ReactNode, SVGProps } from "react";

// Two-tone icons (workspace rule): one colour, the secondary part at 40 %,
// never a second hue. Both parts follow `currentColor`, so an active
// control turning accent recolours the whole icon. Drawn on lucide's 24px
// grid and stroke so they sit next to the lucide icons recast already uses.
// The GIF mode's icons live here; the rest of the app still uses
// single-tone lucide icons.

type IconProps = Omit<SVGProps<SVGSVGElement>, "children">;

function Duo({ primary, secondary, ...props }: IconProps & { primary: ReactNode; secondary: ReactNode }) {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden
      {...props}
    >
      <g opacity={0.4}>{secondary}</g>
      <g>{primary}</g>
    </svg>
  );
}

export const PlayIcon = (p: IconProps) => (
  <Duo {...p} secondary={<path d="M7 4.5v15l12-7.5z" fill="currentColor" stroke="none" />} primary={<path d="M7 4.5v15l12-7.5z" />} />
);

export const PauseIcon = (p: IconProps) => (
  <Duo
    {...p}
    secondary={
      <>
        <rect x="6" y="5" width="4" height="14" rx="1" fill="currentColor" stroke="none" />
        <rect x="14" y="5" width="4" height="14" rx="1" fill="currentColor" stroke="none" />
      </>
    }
    primary={
      <>
        <rect x="6" y="5" width="4" height="14" rx="1" />
        <rect x="14" y="5" width="4" height="14" rx="1" />
      </>
    }
  />
);

/** One frame back: a bar the triangle runs into. */
export const FrameBackIcon = (p: IconProps) => (
  <Duo {...p} secondary={<path d="M18 6v12l-8-6z" fill="currentColor" />} primary={<path d="M6 5v14" />} />
);

export const FrameForwardIcon = (p: IconProps) => (
  <Duo {...p} secondary={<path d="M6 6v12l8-6z" fill="currentColor" />} primary={<path d="M18 5v14" />} />
);

/** Set the selection start: an opening bracket with the playhead. */
export const MarkInIcon = (p: IconProps) => (
  <Duo {...p} secondary={<path d="M13 8l4 4-4 4" />} primary={<path d="M10 4H6v16h4" />} />
);

export const MarkOutIcon = (p: IconProps) => (
  <Duo {...p} secondary={<path d="M11 8l-4 4 4 4" />} primary={<path d="M14 4h4v16h-4" />} />
);

export const GifIcon = (p: IconProps) => (
  <Duo
    {...p}
    secondary={<rect x="2.5" y="5" width="19" height="14" rx="3" fill="currentColor" stroke="none" />}
    primary={<path d="M10 8.5v7l5.5-3.5z" fill="currentColor" />}
  />
);

export const FolderIcon = (p: IconProps) => (
  <Duo
    {...p}
    secondary={<path d="M3 10h18v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" fill="currentColor" stroke="none" />}
    primary={<path d="M3 18V6a2 2 0 0 1 2-2h4l2 2.5h8a2 2 0 0 1 2 2V18a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />}
  />
);

export const OpenIcon = (p: IconProps) => (
  <Duo
    {...p}
    secondary={<path d="M18 13v5a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h5" />}
    primary={<path d="M15 3h6v6M10 14L21 3" />}
  />
);

export const OptionsIcon = (p: IconProps) => (
  <Duo
    {...p}
    secondary={<path d="M4 7h16M4 17h16" />}
    primary={
      <>
        <circle cx="9" cy="7" r="2.2" fill="currentColor" />
        <circle cx="15" cy="17" r="2.2" fill="currentColor" />
      </>
    }
  />
);

export const WarningIcon = (p: IconProps) => (
  <Duo
    {...p}
    secondary={<path d="M10.3 3.9 2.4 17.6A2 2 0 0 0 4.1 20.6h15.8a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z" fill="currentColor" stroke="none" />}
    primary={<path d="M12 9v4M12 17h.01" />}
  />
);

export const StopIcon = (p: IconProps) => (
  <Duo
    {...p}
    secondary={<rect x="5" y="5" width="14" height="14" rx="2" fill="currentColor" stroke="none" />}
    primary={<rect x="5" y="5" width="14" height="14" rx="2" />}
  />
);
