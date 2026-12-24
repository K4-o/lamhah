# لمحة (Lamhah)

> Lightweight Windows utility written in Rust for instant screen translation, offline QR reading, and quick screenshots.

<p align="center">
  <a href="https://github.com/K4-o/lamhah/releases/download/v1.0.0/Lamhah-v1.0.0-win64-setup.exe">
    <img src="https://img.shields.io/badge/Download_for_Windows-v1.0.0-4F46E5?style=for-the-badge&logo=windows&logoColor=white" height="44" alt="Download Lamhah for Windows" />
  </a>
</p>

أداة بسيطة وخفيفة لويندوز لترجمة أي نص على الشاشة، أخذ لقطات شاشة، وقراءة أكواد QR بدون تعقيد.

بنيتها بلغة Rust عشان تكون سريعة وتشتغل بالخلفية بأقل استهلاك ممكن (حجمها أقل من 1 ميجا وتستهلك ~2.5 ميجا من الرام).

## التحميل

اضغط زر **Download for Windows** بالأعلى للتحميل المباشر، أو تصفّح [جميع الإصدارات](https://github.com/K4-o/lamhah/releases).

## وش يسوي؟

- **ترجمة الشاشة (`Alt + Q`):** حدد أي نص على الشاشة (صور، PDF، فيديو، ألعاب) وتطلع لك الترجمة مباشرة. تقدر تعدل النص الملتقط لو فيه حرف غلط وتتحدث الترجمة تلقائياً.
- **قراءة QR تلقائياً:** بنفس اختصار الترجمة، حدد أي كود QR ويقرأه بدون إنترنت.
- **لقط الشاشة (`Alt + S`):** يجمّد الشاشة عشان تلتقط بسهولة، مع خيارات النسخ، الحفظ، أو معاينة سريعة للرسم والطمس والقص.
- **خيارات متقدمة (اختيارية):** يشتغل مجاناً مباشرة، وإذا حبيت تقدر تربطه بمفتاح Gemini أو OpenAI من الإعدادات.
- **تحديثات تلقائية:** يتحقق من التحديثات الجديدة من GitHub Releases مباشرة.

## متطلبات بسيطة

- Windows 10 أو Windows 11 (64-bit).
- قراءة النصوص تعتمد على لغات ويندوز المثبّتة بجهازك (تأكد من إضافة الإنجليزية أو العربية من إعدادات اللغة في ويندوز).

## البناء من المصدر

```powershell
cargo build --release -p lamhah
```

## الترخيص

[MIT](LICENSE)
