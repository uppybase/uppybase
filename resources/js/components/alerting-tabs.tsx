import { Link, usePage } from '@inertiajs/react';

import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';

const tabs = [
    { href: '/automations', label: t('alerting.tabs.automations') },
    { href: '/notifications', label: t('alerting.tabs.channels') },
    { href: '/alerting/limits', label: t('alerting.tabs.limits') },
];

/** Who hears about what, where they hear it, and how much: the three pages behind Alerting in the menu. */
export function AlertingTabs() {
    const { url } = usePage();

    return (
        <nav aria-label={t('nav.alerting')} className="-mt-2 mb-8 flex gap-1 overflow-x-auto border-b">
            {tabs.map((tab) => {
                const isCurrent = url.startsWith(tab.href);

                return (
                    <Link
                        key={tab.href}
                        href={tab.href}
                        aria-current={isCurrent ? 'page' : undefined}
                        className={cn(
                            '-mb-px border-b-2 border-transparent px-3 pt-1 pb-2.5 text-sm font-medium whitespace-nowrap text-muted-foreground outline-none transition-colors hover:text-foreground focus-visible:text-foreground',
                            isCurrent && 'border-brand text-foreground',
                        )}
                    >
                        {tab.label}
                    </Link>
                );
            })}
        </nav>
    );
}
