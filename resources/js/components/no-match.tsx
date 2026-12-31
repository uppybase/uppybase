import { cn } from '@/lib/utils';

interface Props {
    /** Says that nothing is left. */
    text: string;
    /** The button that shows everything again. */
    action: string;
    onClear: () => void;
    className?: string;
}

/** In place of a list that a search or filter left empty. */
export function NoMatch({ text, action, onClear, className }: Props) {
    return (
        <p
            className={cn(
                'rounded-xl border border-dashed px-6 py-12 text-center text-sm text-muted-foreground',
                className,
            )}
        >
            {text}{' '}
            <button
                type="button"
                onClick={onClear}
                className="rounded-sm font-medium text-brand outline-none hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
            >
                {action}
            </button>
        </p>
    );
}
