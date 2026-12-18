// Original NEXUS icon set (inline SVG, 24x24 grid, rounded strokes).

import type { CSSProperties } from 'react';

export type IconName =
  | 'chat'
  | 'history'
  | 'memory'
  | 'shield'
  | 'settings'
  | 'send'
  | 'mic'
  | 'stop'
  | 'plus'
  | 'trash'
  | 'check'
  | 'x'
  | 'alert'
  | 'refresh'
  | 'external'
  | 'chevron-right'
  | 'chevron-down'
  | 'image'
  | 'activity'
  | 'minimize'
  | 'maximize'
  | 'restore'
  | 'volume'
  | 'folder'
  | 'lock'
  | 'spark'
  | 'eye'
  | 'clock'
  | 'play';

const PATHS: Record<IconName, JSX.Element> = {
  chat: (
    <path d="M5 5h14a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2h-6l-4 3v-3H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2z" />
  ),
  history: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 7.5V12l3 2" />
    </>
  ),
  memory: (
    <>
      <circle cx="12" cy="12" r="2.6" />
      <circle cx="5" cy="6" r="1.9" />
      <circle cx="19" cy="6" r="1.9" />
      <circle cx="5" cy="18" r="1.9" />
      <circle cx="19" cy="18" r="1.9" />
      <path d="M6.6 7.3l3 2.9M17.4 7.3l-3 2.9M6.6 16.7l3-2.9M17.4 16.7l-3-2.9" />
    </>
  ),
  shield: (
    <>
      <path d="M12 3l7.5 3v5.5c0 4.4-3 8.2-7.5 9.5-4.5-1.3-7.5-5.1-7.5-9.5V6z" />
      <path d="M9 12l2.2 2.2L15.2 10" />
    </>
  ),
  settings: (
    <>
      <path d="M4 7h9.5M18.5 7H20M4 17h1.5M10.5 17H20" />
      <circle cx="16" cy="7" r="2.2" />
      <circle cx="8" cy="17" r="2.2" />
    </>
  ),
  send: (
    <>
      <path d="M4 11.5L20 4l-6 16-3.2-6.8z" />
      <path d="M10.8 13.2L20 4" />
    </>
  ),
  mic: (
    <>
      <rect x="9" y="3" width="6" height="11" rx="3" />
      <path d="M5.5 11.5a6.5 6.5 0 0 0 13 0M12 18v3M8.5 21h7" />
    </>
  ),
  stop: <rect x="6" y="6" width="12" height="12" rx="2.2" fill="currentColor" stroke="none" />,
  plus: <path d="M12 5v14M5 12h14" />,
  trash: <path d="M4 7h16M9 7V4.5h6V7M6.5 7l.8 12.5h9.4L17.5 7M10 11v5M14 11v5" />,
  check: <path d="M5 12.5l4.5 4.5L19 7" />,
  x: <path d="M6 6l12 12M18 6L6 18" />,
  alert: (
    <>
      <path d="M12 4l9 15.5H3z" />
      <path d="M12 10v4.3M12 17.2v.3" />
    </>
  ),
  refresh: <path d="M20 12a8 8 0 1 1-2.34-5.66M20 4v4.5h-4.5" />,
  external: <path d="M14 5h5v5M19 5l-8 8M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4" />,
  'chevron-right': <path d="M9 6l6 6-6 6" />,
  'chevron-down': <path d="M6 9l6 6 6-6" />,
  image: (
    <>
      <rect x="3.5" y="5" width="17" height="14" rx="2.5" />
      <circle cx="9" cy="10" r="1.6" />
      <path d="M4 17l5-4.5 3.5 3 2.5-2 5 4" />
    </>
  ),
  activity: <path d="M3 12h4l2.5-6 4 12 2.5-6H21" />,
  minimize: <path d="M6 12h12" />,
  maximize: <rect x="6" y="6" width="12" height="12" rx="1.6" />,
  restore: (
    <>
      <rect x="5.5" y="9" width="9.5" height="9.5" rx="1.6" />
      <path d="M9 6.5h7.9A1.6 1.6 0 0 1 18.5 8v7.9" />
    </>
  ),
  volume: (
    <>
      <path d="M4 9.5v5h3.5L12 18.5v-13L7.5 9.5z" />
      <path d="M15.5 9a4.5 4.5 0 0 1 0 6M18 6.5a8 8 0 0 1 0 11" />
    </>
  ),
  folder: <path d="M3.5 7a2 2 0 0 1 2-2h4l2 2.2h7a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z" />,
  lock: (
    <>
      <rect x="5" y="10.5" width="14" height="10" rx="2" />
      <path d="M8 10.5V8a4 4 0 0 1 8 0v2.5M12 14.5v2.5" />
    </>
  ),
  spark: <path d="M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8z" />,
  eye: (
    <>
      <path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z" />
      <circle cx="12" cy="12" r="2.8" />
    </>
  ),
  clock: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 7v5l3.5 2" />
    </>
  ),
  play: <path d="M8 5.5v13l10.5-6.5z" />,
};

export function Icon({
  name,
  size = 18,
  className,
  style,
  strokeWidth = 1.8,
}: {
  name: IconName;
  size?: number;
  className?: string;
  style?: CSSProperties;
  strokeWidth?: number;
}) {
  return (
    <svg
      className={className}
      style={style}
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={strokeWidth}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      {PATHS[name]}
    </svg>
  );
}

/** The NEXUS mark: hexagon ring with an N monogram and signal nodes. */
export function NexusMark({ size = 32, withTile = false }: { size?: number; withTile?: boolean }) {
  const id = withTile ? 'tile' : 'plain';
  return (
    <svg width={size} height={size} viewBox="0 0 512 512" aria-hidden="true" focusable="false">
      <defs>
        <linearGradient id={`nx-ring-${id}`} x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#6ef7da" />
          <stop offset="0.5" stopColor="#38bdf8" />
          <stop offset="1" stopColor="#7c86ff" />
        </linearGradient>
        <linearGradient id={`nx-letter-${id}`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#ffffff" />
          <stop offset="1" stopColor="#bfe9ff" />
        </linearGradient>
      </defs>
      {withTile && (
        <>
          <rect x="16" y="16" width="480" height="480" rx="116" fill="#0a1322" />
          <rect x="25" y="25" width="462" height="462" rx="108" fill="none" stroke="#1d2b42" strokeWidth="3" />
        </>
      )}
      <path
        d="M256 80 L408 167.5 V342.5 L256 430 L104 342.5 V167.5 Z"
        fill="none"
        stroke={`url(#nx-ring-${id})`}
        strokeWidth="22"
        strokeLinejoin="round"
      />
      <path
        d="M188 334 V180 L324 334 V180"
        fill="none"
        stroke={`url(#nx-letter-${id})`}
        strokeWidth="38"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <circle cx="256" cy="80" r="17" fill="#6ef7da" />
      <circle cx="104" cy="167.5" r="10" fill="#38bdf8" />
      <circle cx="408" cy="342.5" r="10" fill="#7c86ff" />
    </svg>
  );
}
