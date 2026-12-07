import {
    ArrowDownToLine,
    ArrowUpFromLine,
    BellRing,
    Clock,
    Hourglass,
    Repeat,
    Send,
    ShieldAlert,
    ShieldCheck,
    Split,
    type LucideIcon,
} from 'lucide-react';

import type { NodeCategory, NodeType, StepStatus } from '@/types/automations';

export const nodeIcons: Record<NodeType, LucideIcon> = {
    'trigger.monitor_down': ArrowDownToLine,
    'trigger.monitor_up': ArrowUpFromLine,
    'trigger.certificate_expiring': ShieldAlert,
    'trigger.certificate_renewed': ShieldCheck,
    'logic.condition': Split,
    'logic.delay': Clock,
    'logic.wait_for_resolve': Hourglass,
    'action.notify': Send,
    'action.notify_alerted': BellRing,
    'action.remind': Repeat,
};

/** Category colors come from the tag palette: they sort the cards and never signal state. */
export const categoryStyles: Record<NodeCategory, { tile: string; text: string; accent: string }> = {
    trigger: { tile: 'bg-brand-soft text-brand', text: 'text-brand', accent: 'bg-brand' },
    logic: { tile: 'bg-tag-indigo/15 text-tag-indigo', text: 'text-tag-indigo', accent: 'bg-tag-indigo' },
    action: { tile: 'bg-tag-cyan/15 text-tag-cyan', text: 'text-tag-cyan', accent: 'bg-tag-cyan' },
};

export const stepStyles: Record<StepStatus, string> = {
    succeeded: 'bg-status-up/15 text-status-up',
    waiting: 'bg-status-degraded/15 text-status-degraded',
    failed: 'bg-destructive/15 text-destructive',
    skipped: 'bg-surface-raised text-muted-foreground',
};
