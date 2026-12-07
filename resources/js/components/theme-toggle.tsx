import { Monitor, Moon, Sun } from 'lucide-react';

import { Button } from '@/components/ui/button';
import { WithTooltip } from '@/components/ui/tooltip';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuRadioGroup,
    DropdownMenuRadioItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { useTheme, type ThemePreference } from '@/hooks/use-theme';
import { t } from '@/lib/i18n';

export function ThemeToggle() {
    const { preference, choose } = useTheme();

    return (
        <DropdownMenu>
            <WithTooltip label={t('theme.label')}>
                <DropdownMenuTrigger asChild>
                    <Button variant="ghost" size="icon-sm" aria-label={t('theme.label')}>
                        <Sun className="dark:hidden" />
                        <Moon className="hidden dark:block" />
                    </Button>
                </DropdownMenuTrigger>
            </WithTooltip>
            <DropdownMenuContent align="end">
                <DropdownMenuRadioGroup value={preference} onValueChange={(value) => choose(value as ThemePreference)}>
                    <DropdownMenuRadioItem value="light">
                        <Sun /> {t('theme.light')}
                    </DropdownMenuRadioItem>
                    <DropdownMenuRadioItem value="dark">
                        <Moon /> {t('theme.dark')}
                    </DropdownMenuRadioItem>
                    <DropdownMenuRadioItem value="system">
                        <Monitor /> {t('theme.system')}
                    </DropdownMenuRadioItem>
                </DropdownMenuRadioGroup>
            </DropdownMenuContent>
        </DropdownMenu>
    );
}
