// The shared Rust build cache (cargo-reapi). Every worktree on this machine keeps its own
// `target/` but restores library compiles from one cache, so a fresh worktree or a second agent
// doesn't rebuild Rune, litehtml or SQLite. `scripts/cargo.ts` builds through it; run this file
// to check, inspect or trim the cache:
//
//   bun run cache:doctor | cache:stats | cache:gc [--dry-run]
import { homedir } from "node:os";
import { join } from "node:path";

const GIB = 1024 ** 3;

/** The cache directory, or `undefined` when builds should use plain Cargo. */
export function buildCacheDir(): string | undefined {
  if (process.env.BETTER_MAIL_BUILD_CACHE === "off") return undefined;
  // cargo-reapi is tested on Linux and macOS only.
  if (process.platform !== "linux" && process.platform !== "darwin") return undefined;
  if (!Bun.which("cargo-reapi")) return undefined;
  if (process.env.CARGO_REAPI_CACHE_DIR) return process.env.CARGO_REAPI_CACHE_DIR;
  if (process.platform === "darwin") return join(homedir(), "Library/Caches/cargo-reapi");
  return join(process.env.XDG_CACHE_HOME || join(homedir(), ".cache"), "cargo-reapi");
}

if (import.meta.main) {
  const [command, ...rest] = process.argv.slice(2);
  const dir = buildCacheDir();
  if (!dir) {
    console.error(
      "The build cache is off: install it with `cargo install cargo-reapi --locked` (Linux and macOS), " +
        "and unset BETTER_MAIL_BUILD_CACHE=off.",
    );
    process.exit(1);
  }
  const args: Record<string, string[]> = {
    doctor: ["doctor"],
    stats: ["cache", "stats"],
    // Keep the cache under 50 GiB, and shrink it until 45 GiB are free when the disk drops
    // below 30 GiB free.
    gc: [
      "cache",
      "gc",
      `--max-bytes=${50 * GIB}`,
      `--min-free-bytes=${30 * GIB}`,
      `--target-free-bytes=${45 * GIB}`,
    ],
  };
  if (!command || !args[command]) {
    console.error("Usage: bun scripts/build-cache.ts doctor|stats|gc [options]");
    process.exit(2);
  }
  const child = Bun.spawn(["cargo", "reapi", ...args[command], `--cache-dir=${dir}`, ...rest], {
    stdio: ["inherit", "inherit", "inherit"],
  });
  process.exit(await child.exited);
}
