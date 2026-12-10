// Bundle attribution from the locked desktop dependency graph. Run from any directory.
// Normal and build dependencies cover all supported targets. Dev-only dependencies are excluded.
import { $ } from "bun";
import { readFileSync, readdirSync, writeFileSync, existsSync } from "node:fs";
import { basename, dirname, join, relative, resolve, sep } from "node:path";

const root = resolve(import.meta.dir, "..");
const output = join(root, "apps/desktop/assets/third-party.json");

interface Package {
  id: string;
  name: string;
  version: string;
  source: string;
  manifest_path: string;
  license: string | null;
  license_file: string | null;
}
interface Node {
  id: string;
  deps: { pkg: string; dep_kinds: { kind: string | null }[] }[];
}
interface Notice { name: string; text: string }
interface Component { name: string; version: string; license: string; source: string; notices: Notice[] }

const cargo = await $`cargo metadata --format-version 1 --locked`.cwd(root).quiet().json();
const packages = new Map<string, Package>(cargo.packages.map((p: Package) => [p.id, p]));
const nodes = new Map<string, Node>(cargo.resolve.nodes.map((n: Node) => [n.id, n]));
const workspace = new Set<string>(cargo.workspace_members);
const app = [...workspace].find(id => packages.get(id)?.name === "better-mail-desktop");
if (!app) throw new Error("Cannot find the desktop package in this workspace");

const pending = [app];
const visited = new Set<string>();
while (pending.length) {
  const id = pending.pop()!;
  if (visited.has(id)) continue;
  visited.add(id);
  for (const dep of nodes.get(id)!.deps) {
    if (dep.dep_kinds.some(k => k.kind === null || k.kind === "build")) pending.push(dep.pkg);
  }
}
const vendored = new Set(["litehtml", "litehtml-sys"]);
const external = [...visited].filter(id => !workspace.has(id) || vendored.has(packages.get(id)!.name)).map(id => packages.get(id)!);
const rune = external.find(p => p.name === "rune");
if (!rune) throw new Error("Cannot find Rune's embedded assets");
const runeDir = dirname(rune.manifest_path);
const runeRoot = resolve(runeDir, "../..");

function readNotice(path: string, name = basename(path)): Notice {
  const text = readFileSync(path, "utf8").replace(/\r\n?/g, "\n");
  if (text.includes("\0")) throw new Error("Unexpected binary notice: " + name);
  return { name, text };
}

function packageNotices(pkg: Package): Notice[] {
  const dir = dirname(pkg.manifest_path);
  const files = new Set<string>();
  for (const entry of readdirSync(dir, {withFileTypes: true})) {
    if (!/^(?:unlicen[cs]e|licen[cs]e|copying|copyright|notice)(?:s|$|[-_. ])/i.test(entry.name)) continue;
    if (entry.isFile()) files.add(entry.name);
    if (entry.isDirectory()) {
      for (const file of readdirSync(join(dir, entry.name), {withFileTypes: true})) {
        if (file.isFile()) files.add(join(entry.name, file.name));
      }
    }
  }
  if (pkg.name === "litehtml-sys") {
    files.add("vendor/litehtml/LICENSE");
    files.add("vendor/litehtml/src/gumbo/LICENSE");
  }
  if (pkg.license_file) files.add(relative(dir, resolve(dir, pkg.license_file)));
  const notices = [...files].sort().map(file => readNotice(join(dir, file), file.split(sep).join("/")));
  if (pkg.source === rune!.source && dirname(dir) === join(runeRoot, "crates") && !notices.length) {
    notices.push(readNotice(join(runeRoot, "LICENSE")));
  }
  return notices;
}

function sourceUrl(pkg: Package): string {
  if (pkg.source === "registry+https://github.com/rust-lang/crates.io-index" ||
      vendored.has(pkg.name)) {
    return `https://crates.io/crates/${pkg.name}/${pkg.version}`;
  }
  if (pkg.source === rune!.source) {
    const source = new URL(pkg.source.slice(4));
    return source.origin + source.pathname + "/tree/" + source.hash.slice(1) + "/"
      + relative(runeRoot, dirname(pkg.manifest_path)).split(sep).join("/");
  }
  throw new Error("New dependency source needs an attribution link: " + pkg.source);
}

// Read the installed Inter revision from the TrueType 'name' table, string ID 5.
function interVersion(): string {
  const font = readFileSync(join(runeDir, "assets/Inter-Regular.ttf"));
  for (let n = 0; n < font.readUInt16BE(4); n++) {
    const table = 12 + n * 16;
    if (font.toString("ascii", table, table + 4) !== "name") continue;
    const start = font.readUInt32BE(table + 8);
    const strings = start + font.readUInt16BE(start + 4);
    for (let m = 0; m < font.readUInt16BE(start + 2); m++) {
      const field = start + 6 + m * 12;
      if (font.readUInt16BE(field) !== 3 || font.readUInt16BE(field + 6) !== 5) continue;
      const at = strings + font.readUInt16BE(field + 10);
      const value = Buffer.from(font.subarray(at, at + font.readUInt16BE(field + 8))).swap16().toString("utf16le");
      const version = /^Version ([\d.]+)/.exec(value);
      if (version) return version[1];
    }
  }
  throw new Error("Cannot identify the version of embedded Inter");
}

const rows: Component[] = external.map(pkg => {
  const notices = packageNotices(pkg);
  const license = pkg.license?.replace(/\s*\/\s*/g, " OR ") ?? (pkg.license_file && basename(pkg.license_file));
  if (!license) throw new Error(pkg.name + " " + pkg.version + " declares no license");
  return {name: pkg.name, version: pkg.version, license, source: sourceUrl(pkg), notices};
});

const themeRev = "85e3db8265309e4e300dcb77f099c1492dafd5ef";
rows.push(
  {name: "Better Matrix themes", version: themeRev.slice(0, 8), license: "MIT",
   source: "https://github.com/m43i/better-matrix/tree/" + themeRev,
   notices: [readNotice(join(root, "apps/desktop/src/themes/LICENSE")),
    {name: "Palette credits", text: "The Claude +, T3 Chat and Vercel palettes were adapted from tweakcn.\n\nhttps://tweakcn.com/themes/cmdght103000n04lh3e2ae93r\nhttps://tweakcn.com/editor/theme?theme=t3-chat\nhttps://tweakcn.com/editor/theme?theme=vercel"}]},
  {name: "Google G", version: "v6", license: "Google Branding Guidelines",
   source: "https://developers.google.com/identity/branding-guidelines",
   notices: [{name: "Artwork", text: "Google G mark, provided by Google.\n\nOriginal artwork: https://www.gstatic.com/images/branding/productlogos/googleg/v6/24px.svg\nGoogle branding guidelines: https://developers.google.com/identity/branding-guidelines"}]},
  {name: "Inter", version: interVersion(), license: "OFL-1.1", source: "https://github.com/rsms/inter",
   notices: [readNotice(join(runeDir, "assets/Inter-LICENSE.txt"))]},
  {name: "Microsoft Exchange", version: "2019", license: "PD-textlogo (Commons)",
   source: "https://commons.wikimedia.org/wiki/File:Microsoft_Exchange_(2019-present).svg",
   notices: [{name: "Artwork", text: "Microsoft Exchange mark, designed by the Microsoft Office team. Wikimedia Commons identifies the simple geometric artwork as public domain in copyright and notes that trademark restrictions may apply."}]}
);

const compare = (a: string, b: string) => a < b ? -1 : a > b ? 1 : 0;
const collateVersion = new Intl.Collator("en", {numeric: true});
rows.sort((a, b) => compare(a.name.toLowerCase(), b.name.toLowerCase())
  || collateVersion.compare(a.version, b.version) || compare(a.source, b.source));
const texts: string[] = [];
const index = new Map<string, number>();
const components = rows.map(row => ({...row, notices: row.notices.map(({name, text}) => {
  if (!index.has(text)) { index.set(text, texts.length); texts.push(text); }
  return {name, text: index.get(text)!};
})}));
const lines = (values: unknown[]) => values.map(value => "    " + JSON.stringify(value)).join(",\n");
const result = '{\n  "components": [\n' + lines(components) + '\n  ],\n  "texts": [\n' + lines(texts) + '\n  ]\n}\n';
if (process.argv.includes("--check")) {
  if (!existsSync(output) || readFileSync(output, "utf8") !== result) {
    console.error("The bundled inventory changed. Regenerate it with bun run third-party.");
    process.exit(1);
  }
} else {
  writeFileSync(output, result);
}
console.log(`${components.length} components; ${texts.length} distinct bundled notices.`);
