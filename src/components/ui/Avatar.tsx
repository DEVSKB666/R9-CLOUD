import { useLocalImage } from "../../lib/localImage";

/** The first letter to show when there is no photo: the name, else the email. */
function initial(name?: string, email?: string): string {
  const source = (name || email || "").trim();
  return source ? source[0].toUpperCase() : "S";
}

/**
 * A person's Google photo, or their initial on the brand gradient while the
 * photo loads or when there is none. The photo is cached on this computer by
 * useLocalImage, so it shows at once on later launches and offline.
 */
export function Avatar({
  name,
  email,
  picture,
  size = 32,
  className = "avatar",
}: {
  name?: string;
  email?: string;
  picture?: string;
  size?: number;
  className?: string;
}) {
  const src = useLocalImage(picture || undefined);
  return (
    <span className={className} style={{ width: size, height: size }} aria-hidden>
      {src ? <img src={src} alt="" draggable={false} /> : initial(name, email)}
    </span>
  );
}
