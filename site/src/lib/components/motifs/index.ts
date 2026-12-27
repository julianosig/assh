import type { Component } from 'svelte';
import type { Motif } from '../../i18n/motifs.ts';
import Cloud from './Cloud.svelte';
import Cycle from './Cycle.svelte';
import Folder from './Folder.svelte';
import Gauge from './Gauge.svelte';
import Image from './Image.svelte';
import Install from './Install.svelte';
import Language from './Language.svelte';
import Lock from './Lock.svelte';
import Port from './Port.svelte';
import Progress from './Progress.svelte';
import Shield from './Shield.svelte';
import Socket from './Socket.svelte';
import Tabs from './Tabs.svelte';
import Terminal from './Terminal.svelte';
import Upload from './Upload.svelte';
import Vault from './Vault.svelte';

/** The illustration drawn for each motif name a card may use. */
export const art: Record<Motif, Component> = {
	terminal: Terminal,
	install: Install,
	cycle: Cycle,
	socket: Socket,
	gauge: Gauge,
	tabs: Tabs,
	upload: Upload,
	progress: Progress,
	folder: Folder,
	port: Port,
	image: Image,
	language: Language,
	vault: Vault,
	lock: Lock,
	cloud: Cloud,
	shield: Shield
};
