import { WithTooltip } from '@/components/ui/tooltip';
import { Check, Copy } from 'lucide-react';
import { useState } from 'react';

import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';

interface Props {
    value: string;
    /** What the copy button says to screen readers, when "Copy" alone is ambiguous. */
    label?: string;
    /** Keeps line breaks, for multi-line snippets such as a curl command. */
    multiline?: boolean;
}

/** A read-only value shown in full, with a copy button, for secrets and links that are shown once. */
export function CopyField({ value, label, multiline = false }: Props) {
    const [copied, setCopied] = useState(false);

    async function copy() {
        await navigator.clipboard.writeText(value);
        setCopied(true);
        setTimeout(() => setCopied(false), 2000);
    }

    return (
        <div className="relative rounded-lg border bg-background">
            <code
                className={cn(
                    'block py-2.5 pr-12 pl-3 font-mono text-[13px] leading-relaxed break-all',
                    multiline && 'whitespace-pre-wrap',
                )}
            >
                {value}
            </code>
            <WithTooltip label={t(copied ? 'apiKeys.copied' : 'apiKeys.copy')}>
                <button
                    type="button"
                    onClick={() => void copy()}
                    aria-label={label ?? t(copied ? 'apiKeys.copied' : 'apiKeys.copy')}
                    className="absolute top-1.5 right-1.5 flex size-8 items-center justify-center rounded-md text-muted-foreground transition-colors outline-none hover:bg-accent hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50"
                >
                    {copied ? <Check className="size-4 text-status-up" /> : <Copy className="size-4" />}
                </button>
            </WithTooltip>
        </div>
    );
}
