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
		primary: 'मुख्य मेन्यू',
		features: 'फ़ीचर्स',
		install: 'इंस्टॉल',
		docs: 'डॉक्स',
		language: 'भाषा'
	},
	hero: {
		title: 'वो SSH workspace जिसकी कमी थी',
		lead: 'आपके और ',
		emphasis: 'आपके एजेंट्स के लिए।',
		summary:
			'Wi-Fi चला जाए, लैपटॉप स्लीप में जाए: आपके shell और एजेंट्स सर्वर पर चलते रहते हैं। आपके SSH के ऊपर बना, उसकी जगह नहीं।',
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
