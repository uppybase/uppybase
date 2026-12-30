import { expect, test, type Page } from '@playwright/test';

const admin = { name: 'Ada Admin', email: 'ada@example.com', password: 'correct horse battery' };

// Every page an admin can reach from the menu and the settings.
const pages = [
    '/',
    '/monitors',
    '/services',
    '/incidents',
    '/maintenance',
    '/status-pages',
    '/notifications',
    '/alerting/limits',
    '/automations',
    '/logs',
    '/settings/profile',
    '/settings/security',
    '/settings/team',
    '/settings/groups',
    '/settings/tags',
    '/settings/environments',
    '/settings/import',
    '/settings/mail',
    '/settings/mail-log',
    '/settings/backups',
    '/settings/move',
    '/settings/api-keys',
    '/settings/api-reference',
];

/** Collects what goes wrong in the browser itself, such as an exception that leaves a page blank. */
function watchForErrors(page: Page): string[] {
    const errors: string[] = [];

    page.on('pageerror', (error) => errors.push(`${page.url()}: ${error.message}`));
    page.on('response', (response) => {
        if (response.status() >= 500 || (response.status() === 404 && response.url().includes('/build/'))) {
            errors.push(`${response.status()} ${response.url()}`);
        }
    });

    return errors;
}

test('from an empty installation to an outage on a public page', async ({ page, browser }) => {
    const errors = watchForErrors(page);
    const visitor = await browser.newPage();
    const visitorErrors = watchForErrors(visitor);

    await test.step('set up the installation', async () => {
        await page.goto('/');
        await expect(page).toHaveURL('/setup');
        await page.getByLabel('Name', { exact: true }).fill(admin.name);
        await page.getByLabel('Email').fill(admin.email);
        await page.getByLabel('Password', { exact: true }).fill(admin.password);
        await page.getByLabel('Confirm password').fill(admin.password);
        await page.getByRole('button', { name: 'Create account' }).click();

        await expect(page).toHaveURL('/setup/mail');
        await page.getByRole('link', { name: 'Skip for now' }).click();
        await expect(page).toHaveURL('/setup/backups');
        await page.getByRole('link', { name: 'Skip for now' }).click();
        await expect(page).toHaveURL('/');
    });

    await test.step('log out and in again', async () => {
        await page.context().clearCookies();
        await page.goto('/monitors');
        await expect(page).toHaveURL('/login');
        await page.getByLabel('Email').fill(admin.email);
        await page.getByLabel('Password', { exact: true }).fill(admin.password);
        await page.getByRole('button', { name: 'Log in' }).click();
        await expect(page).toHaveURL('/monitors');
    });

    await test.step('monitor a port that is closed', async () => {
        await page.goto('/monitors/create');
        await page.getByRole('radio', { name: /^TCP/ }).click();
        await page.getByLabel('Name', { exact: true }).fill('Shop');
        // Nothing listens there, inside the worker's own container.
        await page.getByLabel('Host').fill('127.0.0.1');
        await page.getByLabel('Port', { exact: true }).fill('1');
        await page.getByLabel('Retries').fill('0');
        await page.getByRole('button', { name: 'Create monitor' }).click();
        await expect(page).toHaveURL('/monitors');
        await page.getByRole('link', { name: 'Shop', exact: true }).click();
        await expect(page.getByRole('heading', { name: 'Shop' })).toBeVisible();
    });

    await test.step('see the outage without reloading', async () => {
        // The scheduler starts its first round at the next whole minute.
        await expect(page.getByText('Down', { exact: true }).first()).toBeVisible({ timeout: 120_000 });
        await page.goto('/incidents');
        await expect(page.getByRole('link', { name: /Shop/ }).first()).toBeVisible();
    });

    await test.step('publish a status page that shows it', async () => {
        await page.goto('/status-pages/create');
        await page.getByLabel('Name', { exact: true }).fill('Acme status');
        await page.getByLabel('Address', { exact: true }).fill('acme');
        await page.getByRole('checkbox', { name: 'Shop' }).check();
        await page.getByRole('button', { name: 'Create status page' }).click();
        await expect(page).not.toHaveURL('/status-pages/create');

        await visitor.goto('/status/acme');
        await expect(visitor.getByRole('heading', { name: 'Acme status' })).toBeVisible();
        await expect(visitor.getByText('Major outage')).toBeVisible();
    });

    await test.step('open every page', async () => {
        for (const path of pages) {
            await page.goto(path);
            await expect(page, `${path} went elsewhere`).toHaveURL(path);
            await expect(page.getByRole('heading').first(), `${path} is blank`).toBeVisible();
        }
    });

    expect([...errors, ...visitorErrors]).toEqual([]);
});
