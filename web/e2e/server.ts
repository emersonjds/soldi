import { type APIRequestContext, test as base } from "@playwright/test";

const API = process.env.E2E_API_URL ?? process.env.E2E_BASE_URL ?? "http://localhost:8080";
const E2E_TODAY = process.env.E2E_TODAY;

/** Today's `YYYY-MM-DD` in the server's São Paulo calendar: `E2E_TODAY` when set, else the real day (SOL-187). */
export const today = () =>
  E2E_TODAY ?? new Intl.DateTimeFormat("en-CA", { timeZone: "America/Sao_Paulo" }).format(new Date());

/** Every page's `Date` sits at noon São Paulo of `E2E_TODAY`, the day the test-clock server reads (SOL-187). */
export const test = base.extend({
  context: async ({ context }, use) => {
    if (E2E_TODAY) await context.clock.setFixedTime(new Date(`${E2E_TODAY}T12:00:00-03:00`));
    await use(context);
  },
});

/** Skips the flow when no Soldi server answers locally; in CI a missing server fails it. */
export const requireServer = async (request: APIRequestContext) => {
  const health = await request.get(`${API}/api/health`).catch(() => null);
  if (health?.ok()) return;
  const message = `Soldi server unreachable at ${API}/api/health; start it to run this flow.`;
  if (process.env.CI) throw new Error(message);
  test.skip(true, message);
};
