import {
    BellRing,
    Brackets,
    Hash,
    Mail,
    MessageCircle,
    MessageSquare,
    MessagesSquare,
    Network,
    Send,
    Server,
    Siren,
    Smartphone,
    Users,
    Webhook,
    type LucideIcon,
} from 'lucide-react';

import type { ChannelKind } from '@/types';

export const channelIcons: Record<ChannelKind, LucideIcon> = {
    email: Mail,
    slack: Hash,
    discord: MessageCircle,
    telegram: Send,
    teams: Users,
    ntfy: BellRing,
    pagerduty: Siren,
    webhook: Webhook,
    gotify: Server,
    mattermost: MessagesSquare,
    google_chat: MessageSquare,
    pushover: Smartphone,
    matrix: Brackets,
    apprise: Network,
};

export const channelGroups = [
    { key: 'chat', kinds: ['slack', 'teams', 'discord', 'telegram', 'google_chat', 'mattermost', 'matrix'] },
    { key: 'push', kinds: ['pushover', 'ntfy', 'gotify', 'pagerduty'] },
    { key: 'other', kinds: ['email', 'webhook', 'apprise'] },
] as const satisfies { key: string; kinds: ChannelKind[] }[];
