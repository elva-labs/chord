import { expect, it } from "vitest";
import { explanation } from "$lib/permissionRules";

it("explains that Plan blocks a write", () => {
  expect(explanation({ mode: "plan", rule: "readOnly", outcome: "refused", targets: ["retry.ts"], elapsedMs: 1 }))
    .toContain("Plan blocks changes");
});
