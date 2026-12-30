import { Head, Link, usePage } from '@inertiajs/react';
import {
    ArrowLeftRight,
    DatabaseBackup,
    FolderClosed,
    KeyRound,
    Layers,
    Mail,
    MailCheck,
    ShieldCheck,
    Tags,
    Truck,
    UserRound,
    Users,
    type LucideIcon,
} from 'lucide-react';
import type { ReactNode } from 'react';

import { useIsAdmin } from '@/hooks/use-is-admin';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';

interface Props {
    title: string;
    description: string;
    /** The section's primary action, shown level with its title. */
    action?: ReactNode;
    /** For a list with columns, which uses the room a form leaves empty. */
    isWide?: boolean;
    children: ReactNode;
}

const sections: { href: string; label: string; icon: LucideIcon; adminOnly: boolean }[] = [
    { href: '/settings/profile', label: t('settings.profile'), icon: UserRound, adminOnly: false },
    { href: '/settings/team', label: t('settings.team'), icon: Users, adminOnly: true },
    { href: '/settings/groups', label: t('settings.groups'), icon: FolderClosed, adminOnly: true },
    { href: '/settings/tags', label: t('settings.tags'), icon: Tags, adminOnly: true },
    { href: '/settings/environments', label: t('settings.environments'), icon: Layers, adminOnly: true },
    { href: '/settings/mail', label: t('settings.mail'), icon: Mail, adminOnly: true },
    { href: '/settings/mail-log', label: t('settings.mailLog'), icon: MailCheck, adminOnly: true },
    { href: '/settings/backups', label: t('settings.backups'), icon: DatabaseBackup, adminOnly: true },
    { href: '/settings/move', label: t('settings.move'), icon: Truck, adminOnly: true },
    { href: '/settings/import', label: t('settings.import'), icon: ArrowLeftRight, adminOnly: true },
    { href: '/settings/api-keys', label: t('settings.apiKeys'), icon: KeyRound, adminOnly: false },
    { href: '/settings/security', label: t('settings.security'), icon: ShieldCheck, adminOnly: false },
];

export function SettingsLayout({ title, description, action, isWide = false, children }: Props) {
    const { url } = usePage();
    const isAdmin = useIsAdmin();
    const path = url.split('?')[0];
    const isCurrent = (href: string) => path === href || path.startsWith(`${href}/`);

    return (
        <div className="grid gap-8 md:grid-cols-[12rem_minmax(0,1fr)]">
            <Head title={title} />

            <aside>
                <h2 className="px-3 text-xs font-medium tracking-wide text-subtle uppercase">{t('settings.title')}</h2>
                <nav className="mt-2 flex flex-wrap gap-1 md:flex-col">
                    {sections
                        .filter((section) => isAdmin || !section.adminOnly)
                        .map(({ href, label, icon: Icon }) => (
                            <Link
                                key={href}
                                href={href}
                                aria-current={isCurrent(href) ? 'page' : undefined}
                                className={cn(
                                    'flex items-center gap-2 rounded-md px-3 py-1.5 text-sm font-medium text-muted-foreground transition-colors hover:text-foreground',
                                    isCurrent(href) && 'bg-accent text-foreground',
                                )}
                            >
                                <Icon className="size-4" /> {label}
                            </Link>
                        ))}
                </nav>
            </aside>

            <div className={cn('min-w-0', !isWide && 'max-w-2xl')}>
                <div className="flex items-start justify-between gap-4">
                    <div className="min-w-0">
                        <h1 className="text-2xl font-semibold tracking-tight">{title}</h1>
                        <p className="mt-1 text-sm text-muted-foreground">{description}</p>
                    </div>
                    {action && <div className="shrink-0">{action}</div>}
                </div>
                <div className="mt-6 grid gap-6">{children}</div>
            </div>
        </div>
    );
}
