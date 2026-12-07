import type { GitFixture } from "./fake";

/**
 * A tree like a real infrastructure repository's: a folder of roles open
 * with a dozen folders in it, files added, modified and deleted among
 * them, one with a long name, and changes in folders that can be folded.
 */

export const LONG_NAME = "customer-volvo-prod-cross-account-readonly-role.tf";

const change = (path: string, status: string, add: number, del: number) => ({
  path,
  status,
  add,
  del,
  binary: false,
});

const ROLES = [
  "audit",
  "billing-readonly",
  "coretura-portal-dev",
  "coretura-portal-prod",
  "customer-volvo-dev",
  "customer-volvo-prod",
  "data-platform-ingest",
  "identity-center-admins",
  "logging-archive",
  "networking-shared",
  "sandbox",
  "security-tooling",
];

export const TREE_FIXTURE: GitFixture = {
  status: [
    change("docs/guide.md", "M", 3, 1),
    change("github-roles/customer-volvo-prod/main.tf", "M", 6, 2),
    change(`github-roles/${LONG_NAME}`, "A", 48, 0),
    change("github-roles/legacy-roles.tf", "D", 0, 31),
    change("github-roles/main.tf", "M", 12, 3),
    change(".perm-test", "A", 1, 0),
    change("STRUCTURE.md", "M", 4, 1),
  ],
  files: [
    ".github/ci.yml",
    ".github/dependabot.yml",
    "accounts/main.tf",
    "accounts/README.md",
    "docs/guide.md",
    "docs/setup.md",
    ...ROLES.flatMap((role) => [`github-roles/${role}/main.tf`, `github-roles/${role}/policy.json`]),
    `github-roles/${LONG_NAME}`,
    "github-roles/main.tf",
    "github-roles/outputs.tf",
    "github-roles/providers.tf",
    "github-roles/README.md",
    "github-roles/variables.tf",
    "github-roles/versions.tf",
    "modules/role.tf",
    "modules/README.md",
    ".gitignore",
    ".perm-test",
    "README.md",
    "STRUCTURE.md",
  ],
};
