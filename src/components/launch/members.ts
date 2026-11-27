import logo from "../../assets/brand/r9cloud-logo.webp";
import mark from "../../assets/brand/r9-mark.webp";
import nop from "../../assets/brand/member-nop.webp";
import oat from "../../assets/brand/member-oat.webp";
import loy from "../../assets/brand/member-loy.webp";
import fz from "../../assets/brand/member-fz.webp";

export const brand = { logo, mark };

export type Member = { id: string; name: string; image: string; accent: string; glow: string };

/** R9CLUB members, in the order they are introduced. Accents come from each artwork. */
export const members: Member[] = [
  { id: "nop", name: "NOP REMIX", image: nop, accent: "#8B3DFF", glow: "#E8326B" },
  { id: "oat", name: "OAT REMIX", image: oat, accent: "#E040FB", glow: "#FFC83D" },
  { id: "loy", name: "LOY REMIX", image: loy, accent: "#FF3B3B", glow: "#3DD8FF" },
  { id: "fz", name: "FZ REMIX", image: fz, accent: "#0098D8", glow: "#E6E8EB" },
];
