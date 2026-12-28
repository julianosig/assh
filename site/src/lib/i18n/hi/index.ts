import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

export const hi: Dictionary = {
	htmlLang: 'hi',
	ogLocale: 'hi_IN',
	languageName: 'हिन्दी',
	meta: {
		title: 'ASSH: आपके और आपके एजेंट्स के लिए वो SSH workspace जिसकी कमी थी',
		description:
			'कनेक्शन टूटने पर भी आपके shell और एजेंट्स चलते रहते हैं। हर सर्वर का अपना टैब, सर्वर पर सीधे पेस्ट होते स्क्रीनशॉट और एक key से खुलते पोर्ट। आपके SSH के ऊपर बना। सर्वर पर root की ज़रूरत नहीं।'
	},
	nav: {
		skip: 'सीधे कंटेंट पर जाएँ',
		home: 'ASSH होम',
		language: 'भाषा'
	},
	hero: {
		title: 'वो SSH workspace जिसकी कमी थी',
		lead: 'आपके और ',
		emphasis: 'आपके एजेंट्स के लिए।',
		summary:
			'tmux एक सर्वर पर एक shell को ज़िंदा रखता है। ASSH हर सर्वर का हर सेशन ज़िंदा रखता है, खुद दोबारा जुड़ता है, आपके स्क्रीनशॉट आपके एजेंट के prompt में डालता है और उसके पोर्ट आपके कंप्यूटर पर खोलता है। सर्वर पर कुछ इंस्टॉल नहीं करना।',
		badges: [
			{ icon: 'license', strong: 'Open source', rest: 'MIT' },
			{ icon: 'terminal', strong: 'आपका OpenSSH', rest: '~/.ssh/config' },
			{ icon: 'no-root', strong: 'बिना root', rest: 'सर्वर पर' }
		]
	},
	install: {
		heading: 'इंस्टॉल',
		caption: 'macOS (Apple Silicon) और Linux x86_64 · ~/.local/bin में इंस्टॉल, बिना sudo',
		source: 'GitHub पर सोर्स कोड',
		copy: 'कॉपी करें',
		copied: 'कॉपी हो गया',
		failed: 'कॉपी नहीं हुआ'
	},
	features,
	footer: {
		product: 'प्रोडक्ट',
		developers: 'डेवलपर्स',
		project: 'प्रोजेक्ट',
		language: 'भाषा',
		labels: {
			features: 'फ़ीचर्स',
			install: 'इंस्टॉल',
			docs: 'डॉक्यूमेंटेशन',
			releases: 'रिलीज़',
			changelog: 'चेंजलॉग',
			repo: 'GitHub',
			license: 'MIT लाइसेंस',
			issues: 'Issues'
		}
	}
};
