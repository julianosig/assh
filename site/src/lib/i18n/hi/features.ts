import type { Dictionary } from '../types.ts';

/** The moving rows of feature cards, in Hindi. */
export const features: Dictionary['features'] = {
	eyebrow: 'SSH + ASSH',
	title: 'SSH रखिए। वो जोड़िए जो उसमें कभी नहीं था।',
	pause: 'रोकें',
	play: 'चलाएँ',
	rows: [
		{
			name: 'सेशन और सर्वर',
			items: [
				{
					motif: 'cycle',
					title: 'सेशन जो टिके रहें',
					text: 'Wi-Fi गया तो SSH भी गया। ASSH shell चलाए रखता है और टैब वापस लाता है।'
				},
				{
					motif: 'install',
					title: 'कोई सेटअप नहीं',
					text: 'SSH से ख़ुद ही सर्वर पर इंस्टॉल हो जाता है। न tmux, न root।'
				},
				{
					motif: 'tabs',
					title: 'हर सर्वर एक टैब में',
					text: 'एक विंडो, नंबर वाले टैब: Ctrl+B और नंबर।'
				},
				{
					motif: 'gauge',
					title: 'सर्वर का लाइव लोड',
					text: 'Linux सर्वर का CPU, मेमोरी और डिस्क, फ़ुटर में लाइव।'
				},
				{
					motif: 'language',
					title: 'अंग्रेज़ी और पुर्तगाली',
					text: 'बदलने के लिए l दबाएँ; आपकी पसंद याद रहती है।'
				}
			]
		},
		{
			name: 'फ़ाइलें और पोर्ट',
			items: [
				{
					motif: 'upload',
					title: 'फ़ाइलें पेस्ट करें',
					text: 'फ़ाइल कॉपी करें, Ctrl+B p दबाएँ: फ़ाइल सर्वर पर, पाथ टाइप हो चुका।'
				},
				{
					motif: 'image',
					title: 'स्क्रीनशॉट पेस्ट करें',
					text: 'क्लिपबोर्ड की इमेज PNG बनकर अपलोड होती है।'
				},
				{
					motif: 'progress',
					title: 'पहुँचते हुए देखें',
					text: 'प्रोग्रेस बार बताता है कि सर्वर तक कितना पहुँच चुका है।'
				},
				{
					motif: 'folder',
					title: 'ब्राउज़ करें, डाउनलोड करें',
					text: 'Ctrl+B g से सर्वर के फ़ोल्डर खोलें और फ़ाइल सेव करें।'
				},
				{
					motif: 'port',
					title: 'एक key से पोर्ट',
					text: 't दबाएँ और पोर्ट लिखें; वो व्यस्त हो तो अगला ले लिया जाता है।'
				},
				{
					motif: 'terminal',
					title: 'आपका टर्मिनल, जैसा था वैसा',
					text: 'रंग, माउस, लिंक और इमेज सीधे पहुँचते हैं।'
				}
			]
		},
		{
			name: 'डिफ़ॉल्ट रूप से सुरक्षित',
			items: [
				{
					motif: 'vault',
					title: 'एन्क्रिप्टेड वॉल्ट',
					text: 'टैब और सीक्रेट XChaCha20-Poly1305 और Argon2id से सील।'
				},
				{
					motif: 'shield',
					title: 'पोस्ट-क्वांटम',
					text: 'OpenSSH 9+ का key exchange, और सिर्फ़ symmetric keys वाला वॉल्ट।'
				},
				{
					motif: 'lock',
					title: 'ख़ुद लॉक हो जाता है',
					text: 'पाँच मिनट कुछ न करने पर। सेशन चलते रहते हैं।'
				},
				{
					motif: 'cloud',
					title: 'एन्क्रिप्टेड बैकअप',
					text: 'Cloudflare R2 पर जाने से पहले आपकी मशीन पर ही सील।'
				},
				{
					motif: 'socket',
					title: 'कोई खुला पोर्ट नहीं',
					text: 'एजेंट आपके यूज़र के तौर पर एक प्राइवेट सॉकेट पर सुनता है।'
				}
			]
		}
	]
};
