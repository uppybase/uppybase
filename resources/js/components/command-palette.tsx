import { router, usePage } from '@inertiajs/react';
import { Command } from 'cmdk';
import {
    Activity,
    FolderClosed,
    Layers,
    LogOut,
    Monitor,
    Moon,
    Pause,
    Pencil,
    Play,
    Plus,
    Search,
    Sun,
    type LucideIcon,
} from 'lucide-react';
import { useEffect, useState, type ReactNode } from 'react';

import { filterHref } from '@/components/monitor-filters';
import { ServiceStatusDot } from '@/components/service-status';
import { StatusDot } from '@/components/status-dot';
import { useIsAdmin } from '@/hooks/use-is-admin';
import { useTheme } from '@/hooks/use-theme';
import { t } from '@/lib/i18n';
import type { MonitorKind, MonitorStatus } from '@/types';
import type { ServiceStatus } from '@/types/services';
import type { Tag } from '@/types/tags';

interface PaletteMonitor {
    id: string;
    name: string;
    kind: MonitorKind;
    target: string | null;
    status: MonitorStatus;
    paused: boolean;
    tags: Tag[];
    group: string | null;
    environment: string | null;
}

interface PaletteService {
    id: string;
    name: string;
    status: ServiceStatus;
    group: string | null;
}

interface PageProps {
    monitor?: { id?: string; name?: string; paused?: boolean };
    paused?: boolean;
    [key: string]: unknown;
}

export function CommandPalette() {
    const [open, setOpen] = useState(false);
    const [monitors, setMonitors] = useState<PaletteMonitor[]>([]);
    const [services, setServices] = useState<PaletteService[]>([]);
    const [shortcut] = useState(() =>
        typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.userAgent) ? '⌘K' : 'Ctrl K',
    );
    const { props } = usePage<PageProps>();
    const { choose } = useTheme();
    const isAdmin = useIsAdmin();

    useEffect(() => {
        function toggle(event: KeyboardEvent) {
            if (event.key.toLowerCase() === 'k' && (event.metaKey || event.ctrlKey)) {
                event.preventDefault();
                setOpen((current) => !current);
            }
        }

        document.addEventListener('keydown', toggle);

        return () => document.removeEventListener('keydown', toggle);
    }, []);

    useEffect(() => {
        if (!open) {
            return;
        }

        const request = new AbortController();

        fetch('/command-palette', { headers: { Accept: 'application/json' }, signal: request.signal })
            .then((response) => (response.ok ? (response.json() as Promise<PaletteMonitor[]>) : []))
            .then(setMonitors)
            .catch(() => undefined);
        fetch('/command-palette/services', { headers: { Accept: 'application/json' }, signal: request.signal })
            .then((response) => (response.ok ? (response.json() as Promise<PaletteService[]>) : []))
            .then(setServices)
            .catch(() => undefined);

        return () => request.abort();
    }, [open]);

    function run(action: () => void) {
        setOpen(false);
        action();
    }

    const groups = distinct(monitors.map((monitor) => monitor.group));
    const environments = distinct(monitors.map((monitor) => monitor.environment));

    const current =
        props.monitor?.id && props.monitor.name
            ? { id: props.monitor.id, name: props.monitor.name, paused: props.monitor.paused ?? props.paused ?? false }
            : null;

    return (
        <>
            <button
                type="button"
                onClick={() => setOpen(true)}
                className="flex h-8 items-center gap-2 rounded-md border bg-background px-2.5 text-sm text-muted-foreground transition-colors outline-none hover:border-border-strong hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50"
            >
                <Search className="size-4" />
                <span className="max-sm:sr-only">{t('palette.open')}</span>
                <kbd className="rounded border bg-surface-raised px-1 font-mono text-[11px] max-sm:hidden">
                    {shortcut}
                </kbd>
            </button>

            <Command.Dialog
                open={open}
                onOpenChange={setOpen}
                label={t('palette.open')}
                overlayClassName="fixed inset-0 z-50 bg-black/60 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=open]:animate-in data-[state=open]:fade-in-0"
                contentClassName="fixed top-[18vh] left-1/2 z-50 w-full max-w-[calc(100%-2rem)] -translate-x-1/2 overflow-hidden rounded-xl border bg-popover text-popover-foreground shadow-2xl outline-none data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-95 sm:max-w-xl"
            >
                <div className="flex items-center gap-2 border-b px-4">
                    <Search className="size-4 shrink-0 text-muted-foreground" />
                    <Command.Input
                        placeholder={t('palette.placeholder')}
                        className="h-12 w-full bg-transparent text-sm outline-none placeholder:text-muted-foreground"
                    />
                </div>

                <Command.List className="max-h-[min(24rem,60vh)] overflow-y-auto p-2">
                    <Command.Empty className="py-8 text-center text-sm text-muted-foreground">
                        {t('palette.empty')}
                    </Command.Empty>

                    {isAdmin && current && (
                        <Group heading={t('palette.current')}>
                            <Item
                                icon={Pencil}
                                onSelect={() => run(() => router.visit(`/monitors/${current.id}/edit`))}
                            >
                                {t('palette.edit', { name: current.name })}
                            </Item>
                            <Item
                                icon={current.paused ? Play : Pause}
                                onSelect={() =>
                                    run(() =>
                                        router.visit(`/monitors/${current.id}/pause`, {
                                            method: current.paused ? 'delete' : 'post',
                                            preserveScroll: true,
                                        }),
                                    )
                                }
                            >
                                {t(current.paused ? 'palette.resume' : 'palette.pause', { name: current.name })}
                            </Item>
                        </Group>
                    )}

                    {monitors.length > 0 && (
                        <Group heading={t('palette.monitors')}>
                            {monitors.map((monitor, index) => (
                                <Command.Item
                                    key={monitor.id}
                                    value={`${monitor.name} ${monitor.target ?? ''} ${monitor.group ?? ''} ${monitor.environment ?? ''} ${monitor.tags.map((tag) => tag.name).join(' ')} ${index}`}
                                    onSelect={() => run(() => router.visit(`/monitors/${monitor.id}`))}
                                    className={itemClass}
                                >
                                    <StatusDot
                                        status={monitor.paused ? 'paused' : monitor.status}
                                        still
                                        className="mx-1"
                                    />
                                    <span className="truncate">{monitor.name}</span>
                                    {monitor.group && (
                                        <span className="shrink-[99] truncate text-xs text-muted-foreground">
                                            {monitor.group}
                                        </span>
                                    )}
                                    <span className="ml-auto truncate pl-4 font-mono text-xs text-muted-foreground">
                                        {monitor.target ?? t(`monitors.kind.${monitor.kind}`)}
                                    </span>
                                </Command.Item>
                            ))}
                        </Group>
                    )}

                    {services.length > 0 && (
                        <Group heading={t('palette.services')}>
                            {services.map((service, index) => (
                                <Command.Item
                                    key={service.id}
                                    value={`${service.name} ${service.group ?? ''} service ${index}`}
                                    onSelect={() => run(() => router.visit(`/services/${service.id}`))}
                                    className={itemClass}
                                >
                                    <ServiceStatusDot status={service.status} className="mx-1" />
                                    <span className="truncate">{service.name}</span>
                                    {service.group && (
                                        <span className="shrink-[99] truncate text-xs text-muted-foreground">
                                            {service.group}
                                        </span>
                                    )}
                                    <span className="ml-auto truncate pl-4 text-xs text-muted-foreground">
                                        {t(`services.status.${service.status}`)}
                                    </span>
                                </Command.Item>
                            ))}
                        </Group>
                    )}

                    {groups.length + environments.length > 0 && (
                        <Group heading={t('palette.filters')}>
                            {groups.map((name) => (
                                <Item
                                    key={`group-${name}`}
                                    icon={FolderClosed}
                                    onSelect={() => run(() => router.visit(filterHref({ group: name })))}
                                >
                                    {t('palette.group', { name })}
                                </Item>
                            ))}
                            {environments.map((name) => (
                                <Item
                                    key={`environment-${name}`}
                                    icon={Layers}
                                    onSelect={() => run(() => router.visit(filterHref({ environment: name })))}
                                >
                                    {t('palette.environment', { name })}
                                </Item>
                            ))}
                        </Group>
                    )}

                    <Group heading={t('palette.actions')}>
                        {isAdmin && (
                            <Item icon={Plus} onSelect={() => run(() => router.visit('/monitors/create'))}>
                                {t('palette.newMonitor')}
                            </Item>
                        )}
                        <Item icon={Activity} onSelect={() => run(() => router.visit('/monitors'))}>
                            {t('palette.goToMonitors')}
                        </Item>
                        <Item icon={LogOut} onSelect={() => run(() => router.post('/logout'))}>
                            {t('palette.logout')}
                        </Item>
                    </Group>

                    <Group heading={t('palette.theme')}>
                        <Item icon={Sun} onSelect={() => run(() => choose('light'))}>
                            {t('theme.light')}
                        </Item>
                        <Item icon={Moon} onSelect={() => run(() => choose('dark'))}>
                            {t('theme.dark')}
                        </Item>
                        <Item icon={Monitor} onSelect={() => run(() => choose('system'))}>
                            {t('theme.system')}
                        </Item>
                    </Group>
                </Command.List>
            </Command.Dialog>
        </>
    );
}

/** Every name once, in the order people read them. */
function distinct(names: (string | null)[]): string[] {
    return [...new Set(names.filter((name): name is string => name !== null))].sort((a, b) =>
        a.localeCompare(b, undefined, { sensitivity: 'base' }),
    );
}

const itemClass =
    'flex cursor-default items-center gap-2 rounded-md px-2 py-2 text-sm outline-none select-none data-[selected=true]:bg-accent data-[selected=true]:text-accent-foreground';

function Group({ heading, children }: { heading: string; children: ReactNode }) {
    return (
        <Command.Group
            heading={heading}
            className="[&_[cmdk-group-heading]]:px-2 [&_[cmdk-group-heading]]:py-1.5 [&_[cmdk-group-heading]]:text-xs [&_[cmdk-group-heading]]:font-medium [&_[cmdk-group-heading]]:text-subtle"
        >
            {children}
        </Command.Group>
    );
}

function Item({ icon: Icon, onSelect, children }: { icon: LucideIcon; onSelect: () => void; children: ReactNode }) {
    return (
        <Command.Item onSelect={onSelect} className={itemClass}>
            <Icon className="size-4 text-muted-foreground" />
            {children}
        </Command.Item>
    );
}
