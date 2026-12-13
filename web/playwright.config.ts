import { defineConfig, devices } from "@playwright/test";

const port = Number(process.env.MEDIARR_E2E_PORT ?? 17979);
const binary = process.env.MEDIARR_E2E_BINARY ?? "../target/debug/mediarr";
const dataDir = process.env.MEDIARR_E2E_DATA_DIR ?? "../target/e2e-data";

// Every end-to-end test runs at all three sizes: phone, tablet and desktop are equally supported.
export default defineConfig({
  testDir: "./e2e",
  fullyParallel: true,
  forbidOnly: true,
  retries: 0,
  reporter: [["list"], ["json", { outputFile: "test-results/e2e.json" }]],
  use: { baseURL: `http://127.0.0.1:${port}`, trace: "retain-on-failure" },
  projects: [
    { name: "phone", use: { ...devices["Pixel 7"] } },
    { name: "tablet", use: { ...devices["Desktop Chrome"], viewport: { width: 820, height: 1180 }, hasTouch: true, isMobile: false } },
    { name: "desktop", use: { ...devices["Desktop Chrome"], viewport: { width: 1440, height: 900 } } },
  ],
  webServer: {
    command: `${binary} --bind 127.0.0.1 --port ${port} --data-dir ${dataDir} --safe-mode`,
    url: `http://127.0.0.1:${port}/api/v1/ping`,
    reuseExistingServer: false,
    timeout: 30_000,
  },
});
