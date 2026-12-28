import type { Dictionary } from '../types.ts';

/** The moving rows of feature cards, in Hindi: each one a pain it removes. */
export const features: Dictionary['features'] = {
	eyebrow: 'क्या सुलझाता है',
	title: 'SSH रखिए। वो जोड़िए जो उसमें कभी नहीं था।',
	pause: 'रोकें',
	play: 'चलाएँ',
	rows: [
		{
			name: 'जब कनेक्शन टूटे',
			items: [
				{
					motif: 'cycle',
					title: 'Wi-Fi गया। काम चालू।',
					text: 'सर्वर पर shell और एजेंट्स चलते रहते हैं। टैब वहीं लौटता है जहाँ था।'
				},
				{
					motif: 'tabs',
					title: 'हर एजेंट का अपना टैब',
					text: 'हर सर्वर और हर एजेंट एक ही विंडो में। Ctrl+B और नंबर।'
				},
				{
					motif: 'gauge',
					title: 'देखें सर्वर को क्या खा रहा है',
					text: 'CPU, मेमोरी और डिस्क, फ़ुटर में लाइव।'
				},
				{
					motif: 'install',
					title: 'कोई सेटअप नहीं',
					text: 'न tmux, न root। ASSH, SSH से ख़ुद इंस्टॉल हो जाता है।'
				},
				{
					motif: 'terminal',
					title: 'आपका टर्मिनल, जैसा था वैसा',
					text: 'रंग, माउस, लिंक और इमेज सीधे पहुँचते हैं।'
				}
			]
		},
		{
			name: 'फ़ाइलें और पोर्ट',
			items: [
				{
					motif: 'image',
					title: 'एजेंट को स्क्रीनशॉट दिखाएँ',
					text: 'कॉपी करें, Ctrl+B p दबाएँ। पाथ सीधे प्रॉम्प्ट में।'
				},
				{
					motif: 'upload',
					title: 'फ़ाइलें पेस्ट करें, scp भूल जाएँ',
					text: 'कॉपी की हुई फ़ाइलें सर्वर पर, पाथ अपने-आप टाइप।'
				},
				{
					motif: 'folder',
					title: 'फ़ाइलें वापस लाएँ',
					text: 'Ctrl+B g: सर्वर ब्राउज़ करें और डाउनलोड करें।'
				},
				{
					motif: 'port',
					title: 'एजेंट ने जो चलाया, उसे खोलें',
					text: 'Ctrl+B t दबाएँ और पोर्ट लिखें: वो आपके कंप्यूटर पर खुल जाता है।'
				}
			]
		},
		{
			name: 'डिफ़ॉल्ट रूप से सुरक्षित',
			items: [
				{
					motif: 'vault',
					title: 'एन्क्रिप्टेड वॉल्ट',
					text: 'टैब और सीक्रेट आपके पासवर्ड से सील।'
				},
				{
					motif: 'shield',
					title: 'पोस्ट-क्वांटम',
					text: 'वॉल्ट और बैकअप में क्वांटम-प्रतिरोधी एन्क्रिप्शन।'
				},
				{
					motif: 'lock',
					title: 'आप हटें तो लॉक',
					text: 'पाँच मिनट कुछ न करने पर। आपके एजेंट्स चलते रहते हैं।'
				},
				{
					motif: 'cloud',
					title: 'लैपटॉप खोया, डेटा नहीं',
					text: 'keys और टैब के एन्क्रिप्टेड बैकअप, आपके R2 bucket में।'
				},
				{
					motif: 'socket',
					title: 'कोई खुला पोर्ट नहीं',
					text: 'आपके यूज़र के तौर पर, एक प्राइवेट सॉकेट पर चलता है।'
				}
			]
		}
	]
};
