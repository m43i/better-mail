import { $ } from "bun";
import { copyFile, mkdir } from "node:fs/promises";
import { join, resolve } from "node:path";

if (process.platform !== "darwin") {
  console.error("Building a signed Better Mail.app requires macOS and codesign.");
  process.exit(1);
}

const root = resolve(import.meta.dir, "..");
const release = process.argv.includes("--release");
if (release) await $`bun run build:release`.cwd(root);
else await $`bun run build`.cwd(root);
const metadata = await $`cargo metadata --locked --no-deps --format-version 1`.cwd(root).quiet().json();
const desktop = metadata.packages.find((p: { name: string }) => p.name === "better-mail-desktop");
if (!desktop) throw new Error("Cannot locate the Better Mail desktop package.");

const build = join(metadata.target_directory, release ? "release" : "debug");
const app = join(build, "Better Mail.app");
const contents = join(app, "Contents");
await mkdir(join(contents, "MacOS"), { recursive: true });
const resources = join(contents, "Resources");
await mkdir(resources, { recursive: true });
const iconset = join(build, "better-mail.iconset");
await mkdir(iconset, { recursive: true });
const icon = join(root, "packaging/icons/better-mail.png");
for (const size of [16, 32, 128, 256, 512]) {
  for (const scale of [1, 2]) {
    const file = join(iconset, `icon_${size}x${size}${scale === 2 ? "@2x" : ""}.png`);
    await $`sips -z ${size * scale} ${size * scale} ${icon} --out ${file}`.quiet();
  }
}
await $`iconutil -c icns ${iconset} -o ${join(resources, "better-mail.icns")}`;
await copyFile(join(build, "better-mail"), join(contents, "MacOS", "better-mail"));
const info = await Bun.file(join(root, "apps/desktop/macos/Info.plist")).text();
await Bun.write(join(contents, "Info.plist"), info.replaceAll("@VERSION@", desktop.version));
await $`codesign --force --sign - --identifier com.bettermail.Desktop ${app}`;
await $`codesign --verify --strict ${app}`;
console.log(app);
