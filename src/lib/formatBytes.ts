/** Formats a byte count cleanly (`0 B`, `42 KB`, `1.2 MB`, `312 MB`, `1 GB`). */
export function formatBytes(bytes: number): string {
  const safe = Math.max(0, bytes);
  if (safe === 0) return "0 B";
  const KiB = 1024;
  const MiB = 1024 * KiB;
  const GiB = 1024 * MiB;
  if (safe < KiB) return `${Math.round(safe)} B`;
  if (safe < MiB) return `${Math.max(1, Math.round(safe / KiB))} KB`;
  if (safe < GiB) {
    const mb = safe / MiB;
    return mb < 10 ? `${mb.toFixed(1).replace(/\.0$/, "")} MB` : `${Math.round(mb)} MB`;
  }
  const gb = safe / GiB;
  return `${gb.toFixed(1).replace(/\.0$/, "")} GB`;
}
