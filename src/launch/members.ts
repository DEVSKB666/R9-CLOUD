import logo from "../assets/brand/r9cloud-logo.webp";
/** The square R9 tile (the app icon): the logo wherever one small mark is shown. */
import mark from "../assets/brand/r9-app.webp";
import nop from "../assets/brand/member-nop.webp";
import oat from "../assets/brand/member-oat.webp";
import loy from "../assets/brand/member-loy.webp";
import fz from "../assets/brand/member-fz.webp";
import nopBlur from "../assets/brand/member-nop-blur.webp";
import oatBlur from "../assets/brand/member-oat-blur.webp";
import loyBlur from "../assets/brand/member-loy-blur.webp";
import fzBlur from "../assets/brand/member-fz-blur.webp";

export const brand = { logo, mark };

/** `backdrop` is a tiny pre-blurred copy (about 1 KB) stretched full-screen: the
 *  same look as a CSS blur, without the GPU blurring every frame. */
export type Member = { id: string; name: string; image: string; backdrop: string; accent: string; glow: string };

/** R9CLUB members, in the order they are introduced. Accents come from each artwork. */
export const members: Member[] = [
  { id: "nop", name: "NOP REMIX", image: nop, backdrop: nopBlur, accent: "#8B3DFF", glow: "#E8326B" },
  { id: "oat", name: "OAT REMIX", image: oat, backdrop: oatBlur, accent: "#E040FB", glow: "#FFC83D" },
  { id: "loy", name: "LOY REMIX", image: loy, backdrop: loyBlur, accent: "#FF3B3B", glow: "#3DD8FF" },
  { id: "fz", name: "FZ REMIX", image: fz, backdrop: fzBlur, accent: "#0098D8", glow: "#E6E8EB" },
];
