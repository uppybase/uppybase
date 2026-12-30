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

import { t } from '@/lib/i18n';

/** The main menu. */
export const navigation = [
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

export const settingsSections: { href: string; label: string; icon: LucideIcon; adminOnly: boolean }[] = [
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

/** Every page the command palette can go to, with the part of the app it is in when its name alone does not tell. */
export const pages: { href: string; label: string; within?: string; adminOnly: boolean }[] = [
    ...navigation.filter(({ href }) => href !== '/automations'),
    { href: '/services', label: t('services.title'), adminOnly: false },
    { href: '/automations', label: t('alerting.tabs.automations'), within: t('nav.alerting'), adminOnly: true },
    { href: '/notifications', label: t('alerting.tabs.channels'), within: t('nav.alerting'), adminOnly: true },
    { href: '/alerting/limits', label: t('alerting.tabs.limits'), within: t('nav.alerting'), adminOnly: true },
    ...settingsSections.map(({ href, label, adminOnly }) => ({ href, label, within: t('nav.settings'), adminOnly })),
];
