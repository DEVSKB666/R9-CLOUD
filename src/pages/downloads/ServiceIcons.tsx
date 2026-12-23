/** SVG icons for each streaming service — branded colors, clean vectors. */

import type { StreamingService } from "./types";

interface IconProps {
  size?: number;
  className?: string;
}

function YouTubeIcon({ size = 20, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" className={className}>
      <rect x="2" y="4" width="20" height="16" rx="4" fill="#FF0000" />
      <path d="M10 8.5v7l6-3.5-6-3.5z" fill="#fff" />
    </svg>
  );
}

function YouTubeMusicIcon({ size = 20, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" className={className}>
      <circle cx="12" cy="12" r="10" fill="#FF0000" />
      <circle cx="12" cy="12" r="4" fill="none" stroke="#fff" strokeWidth="1.5" />
      <path d="M10.5 9.5v5l4.5-2.5-4.5-2.5z" fill="#fff" />
    </svg>
  );
}

function SoundCloudIcon({ size = 20, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" className={className}>
      <path
        d="M3 16.5v-3M5 17v-5M7 17v-6.5M9 17V9M11 17V7.5M13 17V8M15 17V9.5"
        stroke="#FF5500"
        strokeWidth="1.8"
        strokeLinecap="round"
      />
      <path
        d="M17 17c2.5 0 4.5-1.8 4.5-4s-2-4-4.5-4c-.3 0-.6 0-.9.1C15.6 6.8 13.5 5 11 5"
        stroke="#FF5500"
        strokeWidth="1.5"
        strokeLinecap="round"
        fill="none"
      />
    </svg>
  );
}

function BandcampIcon({ size = 20, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" className={className}>
      <rect x="2" y="4" width="20" height="16" rx="3" fill="#1DA0C3" />
      <path d="M8 16L14 8H17L11 16H8Z" fill="#fff" />
    </svg>
  );
}

function SpotifyIcon({ size = 20, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" className={className}>
      <circle cx="12" cy="12" r="10" fill="#1DB954" />
      <path
        d="M7 10.5c3.5-1 7-0.5 10 1"
        stroke="#fff"
        strokeWidth="1.5"
        strokeLinecap="round"
        fill="none"
      />
      <path
        d="M8 13.5c2.8-0.8 5.5-0.3 8 0.8"
        stroke="#fff"
        strokeWidth="1.3"
        strokeLinecap="round"
        fill="none"
      />
      <path
        d="M9 16.2c2.2-0.6 4.2-0.2 6 0.5"
        stroke="#fff"
        strokeWidth="1.1"
        strokeLinecap="round"
        fill="none"
      />
    </svg>
  );
}

function AppleMusicIcon({ size = 20, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" className={className}>
      <defs>
        <linearGradient id="am-grad" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0%" stopColor="#FC3C44" />
          <stop offset="100%" stopColor="#AF2CC5" />
        </linearGradient>
      </defs>
      <rect x="2" y="2" width="20" height="20" rx="5" fill="url(#am-grad)" />
      <path
        d="M15.5 6v8.5a2 2 0 11-1.5-1.9V8.5L10 9.5v6a2 2 0 11-1.5-1.9V7.5l7-1.5z"
        fill="#fff"
      />
    </svg>
  );
}

function TidalIcon({ size = 20, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" className={className}>
      <rect x="2" y="2" width="20" height="20" rx="4" fill="#000" />
      <path d="M6 10l3-3 3 3-3 3-3-3z" fill="#00FFFF" />
      <path d="M12 10l3-3 3 3-3 3-3-3z" fill="#00FFFF" />
      <path d="M9 13l3-3 3 3-3 3-3-3z" fill="#00FFFF" />
    </svg>
  );
}

function QobuzIcon({ size = 20, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" className={className}>
      <circle cx="12" cy="12" r="10" fill="#2C8C99" />
      <text
        x="12"
        y="16"
        textAnchor="middle"
        fill="#fff"
        fontSize="11"
        fontWeight="700"
        fontFamily="system-ui"
      >
        Q
      </text>
    </svg>
  );
}

function DeezerIcon({ size = 20, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" className={className}>
      <defs>
        <linearGradient id="dz-grad" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0%" stopColor="#A238FF" />
          <stop offset="100%" stopColor="#7C1FCC" />
        </linearGradient>
      </defs>
      <rect x="2" y="2" width="20" height="20" rx="4" fill="url(#dz-grad)" />
      {/* Equalizer bars */}
      <rect x="6" y="13" width="2.5" height="4" rx="0.5" fill="#fff" />
      <rect x="10" y="10" width="2.5" height="7" rx="0.5" fill="#fff" />
      <rect x="14" y="8" width="2.5" height="9" rx="0.5" fill="#fff" />
    </svg>
  );
}

const iconMap: Record<StreamingService, React.FC<IconProps>> = {
  youtube: YouTubeIcon,
  youtube_music: YouTubeMusicIcon,
  soundcloud: SoundCloudIcon,
  bandcamp: BandcampIcon,
  spotify: SpotifyIcon,
  apple_music: AppleMusicIcon,
  tidal: TidalIcon,
  qobuz: QobuzIcon,
  deezer: DeezerIcon,
};

export function ServiceIcon({
  service,
  size = 20,
  className,
}: { service: StreamingService } & IconProps) {
  const Icon = iconMap[service] ?? YouTubeIcon;
  return <Icon size={size} className={className} />;
}

export default ServiceIcon;
