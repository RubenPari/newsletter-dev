import { defineConfig, devices } from "@playwright/test";

const isCI = Boolean(process.env.CI);

export default defineConfig({
  testDir: "./e2e",
  fullyParallel: false,
  workers: 1,
  timeout: 30_000,
  use: {
    baseURL: "http://127.0.0.1:5174",
    locale: "it-IT",
    trace: "on-first-retry",
  },
  projects: [
    {
      name: "chromium",
      use: {
        ...devices["Desktop Chrome"],
        ...(isCI ? {} : { channel: "chrome" }),
      },
    },
  ],
  webServer: [
    {
      command: `cargo run ${isCI ? "" : "--offline "}--manifest-path ../backend/Cargo.toml --bin e2e_server`,
      env: {
        PORT: "3100",
        APP_PASSWORD: "passcode-e2e-2026",
      },
      url: "http://127.0.0.1:3100/api/auth/session",
      reuseExistingServer: false,
      timeout: 60_000,
    },
    {
      command: "pnpm exec vite --port 5174",
      env: {
        VITE_BACKEND_URL: "http://127.0.0.1:3100",
      },
      url: "http://127.0.0.1:5174",
      reuseExistingServer: false,
      timeout: 30_000,
    },
  ],
});
