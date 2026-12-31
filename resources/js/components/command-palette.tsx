import { router, usePage } from '@inertiajs/react';
import { Command } from 'cmdk';
import {
    ArrowRight,
    FolderClosed,
    Layers,
    LoaderCircle,
    LogOut,
    Monitor,
    Moon,
    PanelTop,
    Pause,
    Pencil,
    Play,
    Plus,
    Search,
    Sun,
    Tag,
    type LucideIcon,
} from 'lucide-react';
import { useEffect, useState, type ReactNode } from 'react';

import { filterHref } from '@/components/monitor-filters';
import { ServiceStatusDot } from '@/components/service-status';
import { StatusDot, statusLabel } from '@/components/status-dot';
import { useIsAdmin } from '@/hooks/use-is-admin';
import { useServerSearch } from '@/hooks/use-server-search';
import { useTheme } from '@/hooks/use-theme';
import { t } from '@/lib/i18n';
import { pages } from '@/lib/navigation';
import { matchesWords } from '@/lib/search';
import { cn } from '@/lib/utils';

interface PageProps {
    monitor?: { id?: string; name?: string; paused?: boolean };
    paused?: boolean;
    [key: string]: unknown;
}

export function CommandPalette() {
    const [open, setOpen] = useState(false);
    const [term, setTerm] = useState('');
    // What the person moved to; until they do, the first item is the one Enter opens, whenever it arrives.
    const [chosen, setChosen] = useState<string | null>(null);
    const [hasMoved, setHasMoved] = useState(false);
    const [shortcut] = useState(() =>
        typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.userAgent) ? '⌘K' : 'Ctrl K',
    );
    const { props } = usePage<PageProps>();
    const { choose } = useTheme();
    const isAdmin = useIsAdmin();
    const { found, isPending, hasFailed } = useServerSearch(term, open);

    useEffect(() => {
        function onKeyDown(event: KeyboardEvent) {
            if (event.key.toLowerCase() === 'k' && (event.metaKey || event.ctrlKey)) {
                event.preventDefault();
                setTerm('');
                setHasMoved(false);
                setOpen((current) => !current);
            }
        }

        document.addEventListener('keydown', onKeyDown);

        return () => document.removeEventListener('keydown', onKeyDown);
    }, []);

    function toggle(next: boolean) {
        setOpen(next);
        search('');
    }

    function search(next: string) {
        setTerm(next);
        setHasMoved(false);
    }

    function run(action: () => void) {
        toggle(false);
        action();
    }

    const current =
        props.monitor?.id && props.monitor.name
            ? { id: props.monitor.id, name: props.monitor.name, paused: props.monitor.paused ?? props.paused ?? false }
            : null;

    const visit = (href: string) => () => router.visit(href);
    const isSearching = term.trim() !== '';
    const ofCurrent: Section = {
        heading: t('palette.current'),
        items:
            isAdmin && current
                ? [
                      {
                          value: 'edit',
                          label: t('palette.edit', { name: current.name }),
                          mark: <Mark icon={Pencil} />,
                          onSelect: visit(`/monitors/${current.id}/edit`),
                      },
                      {
                          value: 'pause',
                          label: t(current.paused ? 'palette.resume' : 'palette.pause', { name: current.name }),
                          mark: <Mark icon={current.paused ? Play : Pause} />,
                          onSelect: () =>
                              router.visit(`/monitors/${current.id}/pause`, {
                                  method: current.paused ? 'delete' : 'post',
                                  preserveScroll: true,
                              }),
                      },
                  ].filter((item) => matchesWords(term, [item.label]))
                : [],
    };
    const sections: Section[] = [
        // Someone who searches is more likely after another monitor.
        ...(isSearching ? [] : [ofCurrent]),
        {
            heading: t('palette.monitors'),
            items: found.monitors.map((monitor) => ({
                value: `monitor ${monitor.id}`,
                label: monitor.name,
                mark: (
                    <>
                        <StatusDot status={monitor.status} still className="mx-1" />
                        <span className="sr-only">{statusLabel(monitor.status)}</span>
                    </>
                ),
                aside: monitor.group,
                detail: <span className="font-mono">{monitor.target ?? t(`monitors.kind.${monitor.kind}`)}</span>,
                // Up is what one expects; anything else is worth more than a colour.
                note: monitor.status === 'up' ? null : statusLabel(monitor.status),
                onSelect: visit(`/monitors/${monitor.id}`),
            })),
            more: found.monitors_total - found.monitors.length,
        },
        ...(isSearching ? [ofCurrent] : []),
        {
            heading: t('palette.groups'),
            items: found.groups.map(({ id, name }) => ({
                value: `group ${id}`,
                label: name,
                mark: <Mark icon={FolderClosed} />,
                onSelect: visit(`/groups/${id}`),
            })),
        },
        {
            heading: t('palette.services'),
            items: found.services.map((service) => ({
                value: `service ${service.id}`,
                label: service.name,
                mark: <ServiceStatusDot status={service.status} className="mx-1" />,
                aside: service.group,
                detail: t(`services.status.${service.status}`),
                onSelect: visit(`/services/${service.id}`),
            })),
        },
        {
            heading: t('palette.statusPages'),
            items: found.status_pages.map((page) => ({
                value: `status page ${page.id}`,
                label: page.name,
                mark: <Mark icon={PanelTop} />,
                aside: page.published ? null : t('statusPages.draft'),
                detail: <span className="font-mono">{page.custom_domain ?? `/status/${page.slug}`}</span>,
                onSelect: visit(`/status-pages/${page.id}/edit`),
            })),
        },
        {
            heading: t('palette.filters'),
            items: [
                ...found.environments.map((name) => ({
                    value: `environment ${name}`,
                    label: t('palette.environment', { name }),
                    mark: <Mark icon={Layers} />,
                    onSelect: visit(filterHref({ environment: name })),
                })),
                ...found.tags.map((name) => ({
                    value: `tag ${name}`,
                    label: t('palette.tag', { name }),
                    mark: <Mark icon={Tag} />,
                    onSelect: visit(filterHref({ tag: name })),
                })),
            ],
        },
        {
            heading: t('palette.pages'),
            items: pages
                .filter((page) => isAdmin || !page.adminOnly)
                // The settings only join in once someone looks for them.
                .filter((page) => isSearching || !page.href.startsWith('/settings'))
                .filter((page) => matchesWords(term, [page.label, page.within]))
                .map((page) => ({
                    value: `page ${page.href}`,
                    label: page.label,
                    mark: <Mark icon={ArrowRight} />,
                    detail: page.within,
                    onSelect: visit(page.href),
                })),
        },
        {
            heading: t('palette.actions'),
            items: [
                ...(isAdmin
                    ? [
                          {
                              value: 'new monitor',
                              label: t('palette.newMonitor'),
                              mark: <Mark icon={Plus} />,
                              onSelect: visit('/monitors/create'),
                          },
                      ]
                    : []),
                {
                    value: 'logout',
                    label: t('palette.logout'),
                    mark: <Mark icon={LogOut} />,
                    onSelect: () => router.post('/logout'),
                },
            ].filter((item) => matchesWords(term, [item.label])),
        },
        {
            heading: t('palette.theme'),
            items: (
                [
                    ['light', Sun],
                    ['dark', Moon],
                    ['system', Monitor],
                ] as const
            )
                .map(([theme, icon]) => ({
                    value: `theme ${theme}`,
                    label: t(`theme.${theme}`),
                    mark: <Mark icon={icon} />,
                    onSelect: () => choose(theme),
                }))
                .filter((item) => matchesWords(term, [item.label, t('palette.theme')])),
        },
    ];
    const shown = sections.filter((section) => section.items.length > 0);
    const values = shown.flatMap((section) => section.items.map((item) => item.value));
    const selected = hasMoved && chosen !== null && values.includes(chosen) ? chosen : (values[0] ?? '');

    return (
        <>
            <button
                type="button"
                onClick={() => toggle(true)}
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
                onOpenChange={toggle}
                label={t('palette.open')}
                shouldFilter={false}
                value={selected}
                onValueChange={setChosen}
                onKeyDown={(event) => {
                    if (movingKeys.includes(event.key) || (event.ctrlKey && 'njpk'.includes(event.key))) {
                        setHasMoved(true);
                    }
                }}
                overlayClassName="fixed inset-0 z-50 bg-black/60 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=open]:animate-in data-[state=open]:fade-in-0"
                contentClassName="fixed top-[18vh] left-1/2 z-50 w-full max-w-[calc(100%-2rem)] -translate-x-1/2 overflow-hidden rounded-xl border bg-popover text-popover-foreground shadow-2xl outline-none data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-95 sm:max-w-xl"
            >
                <div className="flex items-center gap-2 border-b px-4">
                    <Search className="size-4 shrink-0 text-muted-foreground" />
                    <Command.Input
                        value={term}
                        onValueChange={search}
                        placeholder={t('palette.placeholder')}
                        className="h-12 w-full bg-transparent text-sm outline-none placeholder:text-muted-foreground"
                    />
                    <LoaderCircle
                        aria-hidden
                        className={cn(
                            'size-4 shrink-0 text-subtle opacity-0 motion-safe:animate-spin',
                            // Only on a slow connection: a quick answer should not flicker.
                            isPending && 'opacity-100 transition-opacity delay-300',
                        )}
                    />
                </div>

                <Command.List
                    onPointerMove={() => setHasMoved(true)}
                    className="max-h-[min(24rem,60vh)] overflow-y-auto p-2"
                >
                    {shown.map(({ heading, items, more = 0 }) => (
                        <Command.Group
                            key={heading}
                            heading={heading}
                            className="[&_[cmdk-group-heading]]:px-2 [&_[cmdk-group-heading]]:py-1.5 [&_[cmdk-group-heading]]:text-xs [&_[cmdk-group-heading]]:font-medium [&_[cmdk-group-heading]]:text-subtle"
                        >
                            {items.map((item) => (
                                <Command.Item
                                    key={item.value}
                                    value={item.value}
                                    onSelect={() => run(item.onSelect)}
                                    className={itemClass}
                                >
                                    {item.mark}
                                    <span className="truncate">{item.label}</span>
                                    {item.aside && (
                                        <span className="shrink-[99] truncate text-xs text-muted-foreground">
                                            {item.aside}
                                        </span>
                                    )}
                                    {item.detail && (
                                        <span className="ml-auto shrink-[9] truncate pl-4 text-xs text-muted-foreground">
                                            {item.detail}
                                        </span>
                                    )}
                                    {item.note && (
                                        <span aria-hidden className="shrink-0 text-xs text-muted-foreground">
                                            {item.note}
                                        </span>
                                    )}
                                </Command.Item>
                            ))}
                            {more > 0 && !isPending && (
                                <p className="px-2 py-1.5 text-xs text-subtle">{t('palette.more', { count: more })}</p>
                            )}
                        </Command.Group>
                    ))}
                </Command.List>
                {(hasFailed || shown.length === 0) && (
                    <p role="status" className="px-4 pt-2 pb-6 text-center text-sm text-muted-foreground">
                        {t(hasFailed ? 'palette.failed' : isPending ? 'palette.searching' : 'palette.empty')}
                    </p>
                )}
            </Command.Dialog>
        </>
    );
}

const movingKeys = ['ArrowDown', 'ArrowUp', 'Home', 'End'];

interface Item {
    /** Unique in the palette. */
    value: string;
    label: string;
    /** The icon or status in front. */
    mark: ReactNode;
    /** Small print beside the name, which gives way first when there is no room. */
    aside?: string | null;
    detail?: ReactNode;
    note?: string | null;
    onSelect: () => void;
}

interface Section {
    heading: string;
    items: Item[];
    /** How many match beyond those listed. */
    more?: number;
}

const itemClass =
    'flex cursor-default items-center gap-2 rounded-md px-2 py-2 text-sm outline-none select-none data-[selected=true]:bg-brand-soft';

function Mark({ icon: Icon }: { icon: LucideIcon }) {
    return <Icon className="size-4 shrink-0 text-muted-foreground" />;
}
