import AppWindow from '@lucide/svelte/icons/app-window';
import Atom from '@lucide/svelte/icons/atom';
import BookOpen from '@lucide/svelte/icons/book-open';
import ClipboardPaste from '@lucide/svelte/icons/clipboard-paste';
import CloudUpload from '@lucide/svelte/icons/cloud-upload';
import FolderDown from '@lucide/svelte/icons/folder-down';
import KeyRound from '@lucide/svelte/icons/key-round';
import LockKeyhole from '@lucide/svelte/icons/lock-keyhole';
import Network from '@lucide/svelte/icons/network';
import Scale from '@lucide/svelte/icons/scale';
import Server from '@lucide/svelte/icons/server';
import Sparkles from '@lucide/svelte/icons/sparkles';
import Terminal from '@lucide/svelte/icons/terminal';
import Timer from '@lucide/svelte/icons/timer';
import Unplug from '@lucide/svelte/icons/unplug';
import UserX from '@lucide/svelte/icons/user-x';

/** Every icon the page draws, by the name the dictionaries use. */
export const icons = {
	window: AppWindow,
	quantum: Atom,
	book: BookOpen,
	paste: ClipboardPaste,
	backup: CloudUpload,
	download: FolderDown,
	key: KeyRound,
	vault: LockKeyhole,
	network: Network,
	license: Scale,
	server: Server,
	features: Sparkles,
	terminal: Terminal,
	timer: Timer,
	unplug: Unplug,
	'no-root': UserX
};

export type IconName = keyof typeof icons;
