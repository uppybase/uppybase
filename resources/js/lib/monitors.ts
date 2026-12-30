/** Whether a monitor in a form's list is one the person is looking for, by its name, address, group or tags. */
export function matchesMonitor(
    monitor: { name: string; target?: string | null; group: string | null; tags?: string[] },
    query: string,
): boolean {
    const needle = query.trim().toLowerCase();

    return [monitor.name, monitor.target, monitor.group, ...(monitor.tags ?? [])].some((text) =>
        (text ?? '').toLowerCase().includes(needle),
    );
}
