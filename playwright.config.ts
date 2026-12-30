import { defineConfig, devices } from '@playwright/test';

// Runs against an installation that nobody has set up yet. See CONTRIBUTING.md.
export default defineConfig({
    testDir: 'tests/browser',
    outputDir: 'target/browser',
    // One story from an empty installation to a public page: every step needs the one before it.
    workers: 1,
    timeout: 300_000,
    expect: { timeout: 15_000 },
    forbidOnly: Boolean(process.env.CI),
    reporter: 'list',
    use: {
        ...devices['Desktop Chrome'],
        // An installed browser, such as `chrome`, in place of the one Playwright downloads.
        channel: process.env.BROWSER_CHANNEL,
        baseURL: process.env.UPPYBASE_URL ?? 'http://localhost:8000',
        locale: 'en-US',
        screenshot: 'only-on-failure',
        trace: 'retain-on-failure',
    },
});
