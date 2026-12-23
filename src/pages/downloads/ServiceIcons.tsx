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

function TikTokIcon({ size = 20, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" className={className}>
      <rect x="2" y="2" width="20" height="20" rx="5" fill="#000" />
      <path d="M15.5 5.5v7a4 4 0 11-2.5-3.7" stroke="#00F2EA" strokeWidth="1.6" strokeLinecap="round" fill="none" />
      <path d="M15.5 5.5c1 .5 2.2.8 3 .8" stroke="#FF0050" strokeWidth="1.6" strokeLinecap="round" fill="none" />
    </svg>
  );
}

function InstagramIcon({ size = 20, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" className={className}>
      <defs>
        <linearGradient id="ig-grad" x1="0" y1="1" x2="1" y2="0">
          <stop offset="0%" stopColor="#F58529" />
          <stop offset="50%" stopColor="#DD2A7B" />
          <stop offset="100%" stopColor="#8134AF" />
        </linearGradient>
      </defs>
      <rect x="2" y="2" width="20" height="20" rx="6" fill="url(#ig-grad)" />
      <circle cx="12" cy="12" r="4" stroke="#fff" strokeWidth="1.5" fill="none" />
      <circle cx="17" cy="7" r="1.2" fill="#fff" />
    </svg>
  );
}

function TwitterIcon({ size = 20, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" className={className}>
      <rect x="2" y="2" width="20" height="20" rx="5" fill="#000" />
      <path d="M7 7l4.5 5L7 17h1.5l3.5-3.8L15 17h2.5l-4.8-5.3L17 7h-1.5l-3.2 3.5L9.5 7H7z" fill="#fff" />
    </svg>
  );
}

function FacebookIcon({ size = 20, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" className={className}>
      <circle cx="12" cy="12" r="10" fill="#1877F2" />
      <path d="M13.5 21v-7.5h2l.5-2.5h-2.5V9.5c0-.8.3-1.5 1.5-1.5h1V6s-1-.2-2-.2c-2 0-3.5 1.2-3.5 3.5v1.7H8.5v2.5H11V21" fill="#fff" />
    </svg>
  );
}

function RedditIcon({ size = 20, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" className={className}>
      <circle cx="12" cy="12" r="10" fill="#FF4500" />
      <circle cx="8.5" cy="12" r="1.3" fill="#fff" />
      <circle cx="15.5" cy="12" r="1.3" fill="#fff" />
      <path d="M9 15c1.2 1 3.8 1 5 0" stroke="#fff" strokeWidth="1.2" strokeLinecap="round" fill="none" />
      <circle cx="17" cy="7" r="1.5" fill="#fff" />
      <path d="M14 6l2.5 1" stroke="#fff" strokeWidth="1" strokeLinecap="round" />
    </svg>
  );
}

function TwitchIcon({ size = 20, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" className={className}>
      <path d="M4 3h16v12l-4 4h-3l-2 2h-2l-2-2H4V3z" fill="#9146FF" />
      <rect x="10" y="7" width="2" height="5" rx="1" fill="#fff" />
      <rect x="14" y="7" width="2" height="5" rx="1" fill="#fff" />
    </svg>
  );
}

function VimeoIcon({ size = 20, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" className={className}>
      <circle cx="12" cy="12" r="10" fill="#1AB7EA" />
      <path d="M9 15c1.5-1 3-4 3.5-5.5.5 1.5 1.5 3 3 3.5-1-1-1-3-.5-5" stroke="#fff" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" fill="none" />
    </svg>
  );
}

function DailymotionIcon({ size = 20, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" className={className}>
      <rect x="2" y="2" width="20" height="20" rx="4" fill="#0066DC" />
      <text x="12" y="16" textAnchor="middle" fill="#fff" fontSize="12" fontWeight="700" fontFamily="system-ui">D</text>
    </svg>
  );
}

function BilibiliIcon({ size = 20, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" className={className}>
      <rect x="2" y="6" width="20" height="14" rx="4" fill="#00A1D6" />
      <rect x="7" y="10" width="3" height="4" rx="1.5" fill="#fff" />
      <rect x="14" y="10" width="3" height="4" rx="1.5" fill="#fff" />
      <path d="M7 6l2-3" stroke="#00A1D6" strokeWidth="1.5" strokeLinecap="round" />
      <path d="M17 6l-2-3" stroke="#00A1D6" strokeWidth="1.5" strokeLinecap="round" />
    </svg>
  );
}

function OtherIcon({ size = 20, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" className={className}>
      <circle cx="12" cy="12" r="10" fill="#666" />
      <path d="M8 12h8M12 8v8" stroke="#fff" strokeWidth="1.5" strokeLinecap="round" />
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
  tiktok: TikTokIcon,
  instagram: InstagramIcon,
  twitter: TwitterIcon,
  facebook: FacebookIcon,
  reddit: RedditIcon,
  twitch: TwitchIcon,
  vimeo: VimeoIcon,
  dailymotion: DailymotionIcon,
  bilibili: BilibiliIcon,
  other: OtherIcon,
};

export function ServiceIcon({
  service,
  size = 20,
  className,
}: { service: StreamingService } & IconProps) {
  const Icon = iconMap[service] ?? OtherIcon;
  return <Icon size={size} className={className} />;
}

export default ServiceIcon;
