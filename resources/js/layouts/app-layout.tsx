import { Link, router, usePage } from '@inertiajs/react';
import { LogOut, Menu, Settings } from 'lucide-react';
import type { ReactNode } from 'react';

import { CommandPalette } from '@/components/command-palette';
import { InstallationBanner } from '@/components/installation-banner';
import { Logo, Wordmark } from '@/components/logo';
import { ThemeToggle } from '@/components/theme-toggle';
import { Toaster } from '@/components/ui/sonner';
import { useFlashToast } from '@/hooks/use-flash-toast';
import { Button } from '@/components/ui/button';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuLabel,
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { useIsAdmin } from '@/hooks/use-is-admin';
import { useTimePreferences } from '@/hooks/use-time-preferences';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { SharedProps } from '@/types';

const navigation = [
    { href: '/', label: t('nav.dashboard'), sections: [], adminOnly: false },
    { href: '/monitors', label: t('nav.monitors'), sections: ['/monitors', '/services'], adminOnly: false },
    { href: '/status-pages', label: t('nav.statusPages'), sections: ['/status-pages'], adminOnly: true },
    { href: '/incidents', label: t('nav.incidents'), sections: ['/incidents'], adminOnly: false },
    { href: '/maintenance', label: t('nav.maintenance'), sections: ['/maintenance'], adminOnly: false },
    {
        href: '/automations',
        label: t('nav.alerting'),
        sections: ['/automations', '/notifications', '/alerting'],
        adminOnly: true,
    },
    { href: '/logs', label: t('nav.logs'), sections: ['/logs'], adminOnly: true },
];

export function AppLayout({ children }: { children: ReactNode }) {
    const { url } = usePage();
    useTimePreferences();
    const isAdmin = useIsAdmin();

    const items = navigation.filter((item) => isAdmin || !item.adminOnly);

    useFlashToast();

    return (
        <div className="min-h-screen">
            <header className="sticky top-0 z-10 border-b bg-background/80 backdrop-blur [view-transition-name:app-header]">
                <div className="mx-auto flex h-14 max-w-6xl items-center gap-3 px-4 sm:gap-6 sm:px-6">
                    <Link href="/" aria-label="uppybase">
                        <Logo live className="sm:hidden" />
                        <Wordmark live className="max-sm:hidden" />
                    </Link>

                    <nav className="flex items-center gap-1 max-xl:hidden">
                        {items.map((item) => (
                            <Link
                                key={item.href}
                                href={item.href}
                                aria-current={isCurrent(url, item) ? 'page' : undefined}
                                className={cn(
                                    'rounded-md px-3 py-1.5 text-sm font-medium whitespace-nowrap text-muted-foreground transition-colors hover:text-foreground',
                                    isCurrent(url, item) && 'bg-accent text-foreground',
                                )}
                            >
                                {item.label}
                            </Link>
                        ))}
                    </nav>

                    <DropdownMenu>
                        <DropdownMenuTrigger asChild>
                            <Button variant="outline" size="sm" className="xl:hidden" aria-label={t('nav.menu')}>
                                <Menu />{' '}
                                {items.find((item) => isCurrent(url, item))?.label ??
                                    (url.startsWith('/settings') ? t('nav.settings') : t('nav.menu'))}
                            </Button>
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="start" className="min-w-48">
                            {items.map((item) => (
                                <DropdownMenuItem
                                    key={item.href}
                                    onSelect={() => router.visit(item.href)}
                                    className={cn(isCurrent(url, item) && 'font-medium text-foreground')}
                                >
                                    {item.label}
                                </DropdownMenuItem>
                            ))}
                        </DropdownMenuContent>
                    </DropdownMenu>

                    <div className="ml-auto flex items-center gap-1">
                        <CommandPalette />
                        <ThemeToggle />
                        <AccountMenu />
                    </div>
                </div>
            </header>

            <InstallationBanner />
            <main className="mx-auto max-w-6xl px-4 py-8 sm:px-6">{children}</main>
            <Toaster />
        </div>
    );
}

function isCurrent(url: string, item: { href: string; sections: string[] }) {
    return url.split('?')[0] === item.href || item.sections.some((section) => url.startsWith(section));
}

function AccountMenu() {
    const { auth, version } = usePage<SharedProps>().props;
    const { user } = auth;

    if (!user) {
        return null;
    }

    return (
        <DropdownMenu>
            <DropdownMenuTrigger asChild>
                <Button variant="ghost" size="icon-sm" aria-label={t('nav.account')}>
                    <span className="flex size-6 items-center justify-center rounded-full bg-brand-soft text-xs font-semibold text-brand">
                        {user.name.charAt(0).toUpperCase()}
                    </span>
                </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="min-w-52">
                <DropdownMenuLabel className="grid gap-0.5">
                    <span>{user.name}</span>
                    <span className="font-mono text-xs font-normal text-muted-foreground">{user.email}</span>
                </DropdownMenuLabel>
                <DropdownMenuSeparator />
                <DropdownMenuItem onSelect={() => router.visit('/settings')}>
                    <Settings /> {t('nav.settings')}
                </DropdownMenuItem>
                <DropdownMenuItem onSelect={() => router.post('/logout')}>
                    <LogOut /> {t('nav.logout')}
                </DropdownMenuItem>
                <DropdownMenuSeparator />
                <p className="px-2 py-1 font-mono text-[11px] text-subtle">{t('nav.version', { version })}</p>
            </DropdownMenuContent>
        </DropdownMenu>
    );
}
