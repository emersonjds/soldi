import { defineRailway, project, service } from "railway/iac";

// Railway Infrastructure as Code; `railway config plan` previews, `railway config apply` applies.
// Service variables stay in the dashboard: DATABASE_URL = ${{Postgres.DATABASE_URL}}, PORT = 8080.
// The partial owns only the soldi service, so an apply never touches the Postgres service.
export const partial = "soldi";

export default defineRailway(() => {
  const soldi = service("soldi", {
    build: {
      buildEnvironment: "V3",
      builder: "DOCKERFILE",
      dockerfilePath: "Dockerfile",
      // No watchPatterns (cleared on Railway): scripts/release.sh uploads `web/` with `railway up`, and Railway
      // matches patterns against the repo root, so any pattern marks the upload SKIPPED (SOL-242).
    },
    healthcheck: "/api/health",
    healthcheckTimeout: 120,
    replicas: { sfo: 1 },
    // Railway stores the default restart policy (ON_FAILURE) as null; declaring it leaves a permanent plan diff.
    deploy: { restartPolicyMaxRetries: 5 },
    domains: ["getsoldi.app", "www.getsoldi.app"],
  });

  return project("soldi", {
    variables: { managed: false },
    resources: [soldi],
  });
});
