// Each semantic version has 1,000 slots: beta.1 through beta.998,
// followed by the stable release at 999. Unsupported versions fail closed.
import { pathToFileURL } from "node:url";

export function androidVersion(version) {
  const match = /^v?(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-beta\.([1-9]\d*))?$/.exec(version);
  if (!match) throw new Error("Expected X.Y.Z or X.Y.Z-beta.N");
  const [, major, minor, patch, beta] = match;
  const parts = [major, minor, patch, beta ?? 999].map(Number);
  if (parts[0] > 209 || parts[1] > 99 || parts[2] > 99 || (beta && parts[3] > 998)) {
    throw new Error("Android version needs major <= 209, minor/patch <= 99, beta <= 998");
  }
  return parts[0] * 10_000_000 + parts[1] * 100_000 + parts[2] * 1_000 + parts[3];
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const version = process.argv[2]?.replace(/^v/, "");
  console.log(JSON.stringify({ version, bundle: { android: { versionCode: androidVersion(version) } } }));
}
