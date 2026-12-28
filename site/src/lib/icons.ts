import Globe from '@lucide/svelte/icons/globe';
import Pause from '@lucide/svelte/icons/pause';
import Play from '@lucide/svelte/icons/play';
import Scale from '@lucide/svelte/icons/scale';
import Terminal from '@lucide/svelte/icons/terminal';
import UserX from '@lucide/svelte/icons/user-x';

/** Every icon the page draws, by the name the components and dictionaries use. */
export const icons = {
	globe: Globe,
	license: Scale,
	terminal: Terminal,
	'no-root': UserX,
	pause: Pause,
	play: Play
};

export type IconName = keyof typeof icons;
