// Prints the name the Android app's file has on the release of a version,
// as the app that links to it says it.
import { androidFile } from "../src/lib/androidFile.ts";

const version = process.argv[2]?.replace(/^v/, "");
if (!version) throw new Error("Expected a version");
console.log(androidFile(version));
