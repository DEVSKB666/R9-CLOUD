/**
 * Exact arithmetic and unit conversion for the assistant: the model writes the
 * expression, this works it out. A small parser, so nothing is ever evaluated
 * as code.
 */
type Token = { kind: "number"; value: number } | { kind: "word"; value: string } | { kind: "sign"; value: string };

const FUNCTIONS: Record<string, (...n: number[]) => number> = {
  sqrt: Math.sqrt, cbrt: Math.cbrt, abs: Math.abs, round: Math.round, floor: Math.floor, ceil: Math.ceil, exp: Math.exp,
  ln: Math.log, log: Math.log10, log10: Math.log10, log2: Math.log2,
  sin: Math.sin, cos: Math.cos, tan: Math.tan, asin: Math.asin, acos: Math.acos, atan: Math.atan,
  min: Math.min, max: Math.max, pow: Math.pow,
};
const CONSTANTS: Record<string, number> = { pi: Math.PI, e: Math.E };

export class CalcError extends Error {}

function tokens(expression: string): Token[] {
  let text = expression.toLowerCase().replace(/×/g, "*").replace(/÷/g, "/").replace(/[−–]/g, "-").replace(/\*\*/g, "^").replace(/π/g, "pi").replace(/√/g, "sqrt").replace(/\bof\b/g, "*").replace(/=\s*$/, "");
  // "1,234,567" is one number; inside a function a comma separates two.
  if (!/[a-z]\s*\(/.test(text)) text = text.replace(/(\d),(?=\d{3}(?!\d))/g, "$1");
  const out: Token[] = [];
  let rest = text.trim();
  while (rest) {
    const m = rest.match(/^(?:(\d+(?:\.\d+)?(?:e[+-]?\d+)?|\.\d+)|([a-z]+\d*)|([-+*/^%(),!]))\s*/);
    if (!m) throw new CalcError(`Cannot read "${rest.slice(0, 12)}"`);
    out.push(m[1] ? { kind: "number", value: Number(m[1]) } : m[2] ? { kind: "word", value: m[2] } : { kind: "sign", value: m[3]! });
    rest = rest.slice(m[0].length);
  }
  return out;
}

/** Work out `expression`; throws a CalcError that says what is wrong. */
export function evaluate(expression: string): number {
  const list = tokens(expression);
  let at = 0;
  const is = (value: string) => list[at]?.kind === "sign" && list[at]!.value === value;
  const take = (value: string) => is(value) && ++at > 0;
  const need = (value: string) => {
    if (!take(value)) throw new CalcError(`Missing "${value}"`);
  };
  const startsValue = () => !!list[at] && (list[at]!.kind !== "sign" || is("("));

  const sum = (): number => {
    let left = product();
    for (;;) {
      if (take("+")) left += product();
      else if (take("-")) left -= product();
      else return left;
    }
  };
  const product = (): number => {
    let left = power();
    for (;;) {
      if (take("*")) left *= power();
      else if (take("/")) {
        const by = power();
        if (by === 0) throw new CalcError("Cannot divide by zero");
        left /= by;
      } else if (take("%")) left %= power();
      // "2pi", "3(4+1)"
      else if (startsValue()) left *= power();
      else return left;
    }
  };
  // -2^2 is -4, 2^-1 is 0.5 and 2^3^2 is 2^9.
  const power = (): number => {
    if (take("-")) return -power();
    if (take("+")) return power();
    const base = suffixed();
    return take("^") ? base ** power() : base;
  };
  const suffixed = (): number => {
    let value = single();
    for (;;) {
      if (is("!")) {
        at++;
        if (!Number.isInteger(value) || value < 0 || value > 170) throw new CalcError("A factorial needs a whole number from 0 to 170");
        value = Array.from({ length: value }, (_, i) => i + 1).reduce((a, b) => a * b, 1);
      } else if (is("%")) {
        // "15%" is a share; "10 % 3" is a remainder.
        at++;
        if (startsValue()) {
          at--;
          return value;
        }
        value /= 100;
      } else return value;
    }
  };
  const single = (): number => {
    const token = list[at++];
    if (!token) throw new CalcError("The expression stops too early");
    if (token.kind === "number") return token.value;
    if (token.kind === "sign") {
      if (token.value !== "(") throw new CalcError(`Unexpected "${token.value}"`);
      const value = sum();
      need(")");
      return value;
    }
    if (Object.hasOwn(CONSTANTS, token.value)) return CONSTANTS[token.value]!;
    if (!Object.hasOwn(FUNCTIONS, token.value)) throw new CalcError(`Unknown word "${token.value}"`);
    need("(");
    const args = [sum()];
    while (take(",")) args.push(sum());
    need(")");
    return FUNCTIONS[token.value]!(...args);
  };

  const value = sum();
  if (at < list.length) throw new CalcError(`Unexpected "${list[at]!.value}"`);
  if (!Number.isFinite(value)) throw new CalcError("There is no such number");
  return tidy(value);
}

/** Without the noise of binary fractions: 0.1 + 0.2 is 0.3. */
const tidy = (n: number) => Number(n.toPrecision(12));

export function formatNumber(n: number): string {
  if (n !== 0 && (Math.abs(n) >= 1e15 || Math.abs(n) < 1e-6)) return n.toExponential(6).replace(/\.?0+e/, "e");
  return n.toLocaleString("en-US", { maximumFractionDigits: 10 });
}

// -------------------------------------------------------------------- units

/** Units of one kind, as their size in the kind's base unit. */
const UNITS: Record<string, Record<string, number>> = {
  length: { "km กิโลเมตร กม": 1000, "m metre metres meter meters เมตร ม": 1, "cm เซนติเมตร เซน ซม": 0.01, "mm มิลลิเมตร มม": 0.001, "um µm micron microns ไมครอน": 1e-6, nm: 1e-9, "in inch inches นิ้ว": 0.0254, "ft foot feet ฟุต": 0.3048, "yd yard yards หลา": 0.9144, "mi mile miles ไมล์": 1609.344, "nmi nauticalmile nauticalmiles ไมล์ทะเล": 1852, "วา": 2, "เส้น": 40, "ly lightyear lightyears ปีแสง": 9.4607304725808e15, "au": 149597870700 },
  weight: { "t tonne tonnes ton ตัน": 1000, "kg kilogram kilograms กิโลกรัม กิโล กก": 1, "g gram grams กรัม": 0.001, "mg มิลลิกรัม มก": 1e-6, "ug µg mcg ไมโครกรัม": 1e-9, "lb lbs pound pounds ปอนด์": 0.45359237, "oz ounce ounces ออนซ์": 0.028349523125, "st stone": 6.35029318 },
  volume: { "m3 m³ ลูกบาศก์เมตร คิว": 1000, "l litre litres liter liters ลิตร": 1, "cl": 0.01, "ml cc cm3 cm³ มิลลิลิตร มล ซีซี": 0.001, "gal gallon gallons แกลลอน": 3.785411784, "qt quart quarts": 0.946352946, "pt pint pints": 0.473176473, "cup cups ถ้วย": 0.2365882365, "floz": 0.0295735295625, "tbsp tablespoon tablespoons ช้อนโต๊ะ": 0.01478676478125, "tsp teaspoon teaspoons ช้อนชา": 0.00492892159375 },
  area: { "km2 km² ตารางกิโลเมตร ตร.กม": 1e6, "m2 m² sqm ตารางเมตร ตร.ม": 1, "cm2 cm² ตารางเซนติเมตร": 1e-4, "ha hectare hectares เฮกตาร์": 1e4, "acre acres เอเคอร์": 4046.8564224, "ft2 ft² sqft ตารางฟุต": 0.09290304, "in2 in² sqin ตารางนิ้ว": 0.00064516, "mi2 mi² sqmi ตารางไมล์": 2589988.110336, "rai ไร่": 1600, "ngan งาน": 400, "sqwa wah2 ตารางวา ตร.ว": 4 },
  speed: { "m/s mps เมตรต่อวินาที": 1, "km/h kmh kph กม./ชม. กิโลเมตรต่อชั่วโมง": 1 / 3.6, "mph mi/h ไมล์ต่อชั่วโมง": 0.44704, "kn kt knot knots นอต": 1852 / 3600, "ft/s fps": 0.3048 },
  data: { "bit bits บิต": 1 / 8, "b byte bytes ไบต์": 1, "kb kilobyte kilobytes": 1e3, "mb megabyte megabytes เมกะไบต์": 1e6, "gb gigabyte gigabytes กิกะไบต์": 1e9, "tb terabyte terabytes เทราไบต์": 1e12, kib: 1024, mib: 1024 ** 2, gib: 1024 ** 3, tib: 1024 ** 4, "kbit": 125, "mbit": 125e3, "gbit": 125e6 },
  time: { "ms millisecond milliseconds มิลลิวินาที": 0.001, "s sec secs second seconds วินาที วิ": 1, "min mins minute minutes นาที": 60, "h hr hrs hour hours ชั่วโมง ชม": 3600, "d day days วัน": 86400, "week weeks สัปดาห์": 604800, "year years ปี": 31556952 },
  angle: { "deg degree degrees ° องศา": 1, "rad radian radians เรเดียน": 180 / Math.PI, "turn turns รอบ": 360 },
  energy: { "j joule joules จูล": 1, "kj กิโลจูล": 1e3, "cal": 4.184, "kcal calorie calories แคลอรี กิโลแคลอรี": 4184, "wh": 3600, "kwh หน่วยไฟ": 3.6e6 },
  power: { "w watt watts วัตต์": 1, "kw กิโลวัตต์": 1e3, "mw": 1e6, "hp horsepower แรงม้า": 745.6998715822702 },
  pressure: { "pa ปาสคาล": 1, "kpa": 1e3, "bar บาร์": 1e5, "psi": 6894.757293168, "atm": 101325, "mmhg": 133.322387415 },
};
const TEMPERATURE: Record<string, "c" | "f" | "k"> = { c: "c", "°c": "c", celsius: "c", เซลเซียส: "c", องศาเซลเซียส: "c", f: "f", "°f": "f", fahrenheit: "f", ฟาเรนไฮต์: "f", องศาฟาเรนไฮต์: "f", k: "k", kelvin: "k", เคลวิน: "k" };

function find(unit: string): { kind: string; size: number } | null {
  const word = unit.trim().toLowerCase().replace(/\s+/g, "").replace(/\.$/, "");
  for (const [kind, list] of Object.entries(UNITS))
    for (const [names, size] of Object.entries(list)) if (names.split(" ").includes(word)) return { kind, size };
  return null;
}

/** `value` in another unit; null when a unit is unknown or the two do not measure the same thing. */
export function convertUnits(value: number, from: string, to: string): number | null {
  const warm = (unit: string) => TEMPERATURE[unit.trim().toLowerCase().replace(/\s+/g, "")];
  const [a, b] = [warm(from), warm(to)];
  if (a && b) {
    const kelvin = a === "k" ? value : a === "c" ? value + 273.15 : ((value - 32) * 5) / 9 + 273.15;
    if (kelvin < 0) return null;
    return tidy(b === "k" ? kelvin : b === "c" ? kelvin - 273.15 : ((kelvin - 273.15) * 9) / 5 + 32);
  }
  const [x, y] = [find(from), find(to)];
  return x && y && x.kind === y.kind ? tidy((value * x.size) / y.size) : null;
}
