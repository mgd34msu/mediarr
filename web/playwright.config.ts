import { dirname, join, resolve } from "node:path";
import { defineConfig, devices } from "@playwright/test";

const firstPort = Number(process.env.MEDIARR_E2E_PORT ?? 17979);
const binary = resolve(process.env.MEDIARR_E2E_BINARY ?? "../target/debug/mediarr");
// The same application with the test tree's fourth media type added; it is built beside the real one.
const fourthBinary = join(dirname(binary), "mediarr-testtype");
const dataDir = resolve(process.env.MEDIARR_E2E_DATA_DIR ?? "../target/e2e-data");

const sizes = {
  phone: { ...devices["Pixel 7"] },
  tablet: { ...devices["Desktop Chrome"], viewport: { width: 820, height: 1180 }, hasTouch: true, isMobile: false },
  desktop: { ...devices["Desktop Chrome"], viewport: { width: 1440, height: 900 } },
};

// Every end-to-end test runs at all three sizes: phone, tablet and desktop are equally
// supported. Each size has servers of its own, so that what one does to the application's
// state (a restore that waits, a cleared log) is never seen by another: the application as
// shipped, and the application with the fourth media type, which runs in safe mode.
const FOURTH = /fourth-type\.spec\.ts$/;
const servers = Object.keys(sizes).flatMap((size, index) => [
  { size, kind: "shipped", port: firstPort + index * 2, command: binary, safeMode: false },
  { size, kind: "fourth", port: firstPort + index * 2 + 1, command: fourthBinary, safeMode: true },
]);
const urlOf = (size: string, kind: string) => `http://127.0.0.1:${servers.find((server) => server.size === size && server.kind === kind)?.port}`;

export default defineConfig({
  testDir: "./e2e",
  fullyParallel: true,
  forbidOnly: true,
  retries: 0,
  // Generous, because the machine that runs these may be busy with other work at the same
  // time: a page that is right a moment later is still right.
  timeout: 60_000,
  expect: { timeout: 10_000 },
  reporter: [["list"], ["json", { outputFile: "test-results/e2e.json" }]],
  use: { trace: "retain-on-failure" },
  metadata: { dataDir },
  projects: Object.entries(sizes).flatMap(([size, device]) => [
    // The size is what the verify script goes by: every test must pass at all three.
    { name: size, metadata: { size }, testIgnore: FOURTH, use: { ...device, baseURL: urlOf(size, "shipped") } },
    { name: `${size}-fourth`, metadata: { size }, testMatch: FOURTH, use: { ...device, baseURL: urlOf(size, "fourth") } },
  ]),
  webServer: servers.map((server) => ({
    command: `${server.command} --bind 127.0.0.1 --port ${server.port} --data-dir ${join(dataDir, `${server.size}-${server.kind}`)}${server.safeMode ? " --safe-mode" : ""}`,
    url: `http://127.0.0.1:${server.port}/api/v1/ping`,
    reuseExistingServer: false,
    timeout: 30_000,
  })),
});
