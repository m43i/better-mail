// Runs Cargo through the shared build cache when cargo-reapi is installed, plain Cargo otherwise
// (CI, Windows, or BETTER_MAIL_BUILD_CACHE=off). Turbo's Cargo tasks call this; arguments go to
// Cargo unchanged. See `scripts/build-cache.ts`.
import { buildCacheDir } from "./build-cache.ts";

const args = process.argv.slice(2);
const dir = buildCacheDir();
const command = dir
  ? ["cargo", "reapi", "--backend=cache", `--cache-dir=${dir}`, "--", ...args]
  : ["cargo", ...args];
const child = Bun.spawn(command, { stdio: ["inherit", "inherit", "inherit"] });
// The terminal sends Ctrl-C to Cargo too; wait for it to stop rather than exiting first.
process.on("SIGINT", () => {});
process.exit(await child.exited);
