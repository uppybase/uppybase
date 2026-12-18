import { Link, usePage } from '@inertiajs/react';

import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';

const tabs = [
    { href: '/monitors', label: t('services.tabs.monitors') },
    { href: '/services', label: t('services.tabs.services') },
];

/** The two ways to look at what is watched: every monitor on its own, or bundled into the services they deliver. */
export function ServiceTabs() {
    const { url } = usePage();

    return (
        <nav aria-label={t('services.tabs.label')} className="inline-flex gap-1 rounded-lg border bg-background p-1">
            {tabs.map((tab) => {
                const isCurrent = url.startsWith(tab.href);

                return (
                    <Link
                        key={tab.href}
                        href={tab.href}
                        aria-current={isCurrent ? 'page' : undefined}
                        className={cn(
                            'rounded-md px-3 py-1 text-sm font-medium text-muted-foreground outline-none transition-colors hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50',
                            isCurrent && 'bg-brand-soft text-brand hover:text-brand',
                        )}
                    >
                        {tab.label}
                    </Link>
                );
            })}
        </nav>
    );
}
