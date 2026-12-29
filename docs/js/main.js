'use strict';

/* Tab pratinjau: jalan tanpa vendor, di semua perangkat. */
(function () {
  var tombol = document.querySelectorAll('.tab-pilih button');
  var nama = document.getElementById('nama-layar');
  var ponsel = document.querySelector('.ponsel');
  var gerakBoleh = window.matchMedia('(prefers-reduced-motion: no-preference)').matches;
  tombol.forEach(function (b) {
    b.addEventListener('click', function () {
      tombol.forEach(function (x) { x.classList.toggle('aktif', x === b); });
      document.querySelectorAll('.layar img').forEach(function (img) {
        var aktif = img.id === 'layar-' + b.dataset.layar;
        img.classList.toggle('aktif', aktif);
        if (aktif) { img.removeAttribute('aria-hidden'); }
        else { img.setAttribute('aria-hidden', 'true'); }
      });
      nama.textContent = b.textContent;
      /* Nudge kecil pakai Web Animations bawaan browser, tanpa library. */
      if (gerakBoleh && ponsel.animate) {
        ponsel.animate(
          [{ transform: 'translateY(4px)' }, { transform: 'translateY(0)' }],
          { duration: 220, easing: 'cubic-bezier(.2,.8,.25,1)' });
      }
    });
  });
})();

/* Scroll native penuh di semua perangkat. Lenis dihapus di v5: smoothWheel+lerp
   mengambil alih roda mouse dan menghaluskan posisi scroll selama banyak frame,
   itu yang terasa berat/lambat di laptop Reyhan, ditambah loop rAF tanpa henti.
   GSAP tinggal satu-satunya vendor, hanya desktop pointer halus tanpa
   reduced-motion, untuk chip melayang + reveal sekali jalan.
   HP/sentuh/reduced-motion: vendor tidak dimuat, konten langsung tampil. */
(function () {
  var boleh = window.matchMedia(
    '(min-width:901px) and (pointer:fine) and (prefers-reduced-motion: no-preference)'
  ).matches;
  if (!boleh) { return; }

  var s = document.createElement('script');
  s.src = 'vendor/gsap.min.js';
  s.onload = mulai;
  /* onerror: halaman tetap utuh tanpa animasi */
  document.head.appendChild(s);

  function mulai() {
    var gsap = window.gsap;

    /* Reveal sekali jalan saat masuk layar. IntersectionObserver bawaan,
       tanpa ScrollTrigger dan tanpa listener scroll. */
    var pengamat = new IntersectionObserver(function (entri) {
      entri.forEach(function (e) {
        if (!e.isIntersecting) { return; }
        pengamat.unobserve(e.target);
        gsap.fromTo(e.target,
          { opacity: 0, y: 14 },
          { opacity: 1, y: 0, duration: 0.28, ease: 'power2.out',
            clearProps: 'opacity,transform' });
      });
    }, { rootMargin: '0px 0px -12% 0px' });
    document.querySelectorAll('[data-reveal]').forEach(function (el) {
      pengamat.observe(el);
    });

    /* Chip hero melayang pelan beda fase. Berhenti total (tween + denyut titik)
       saat hero keluar layar atau tab disembunyikan, supaya tidak ada kerja
       per frame saat pengguna membaca bagian bawah. */
    var hero = document.querySelector('.hero');
    var chipTween = gsap.utils.toArray('.chip').map(function (el, i) {
      return gsap.to(el, { y: -7, duration: 2.6 + i * 0.35, delay: i * 0.45,
        ease: 'sine.inOut', yoyo: true, repeat: -1 });
    });
    function aturChip(jalan) {
      chipTween.forEach(function (t) { jalan ? t.play() : t.pause(); });
      hero.classList.toggle('diam', !jalan);
    }
    new IntersectionObserver(function (entri) {
      aturChip(entri[0].isIntersecting && !document.hidden);
    }).observe(hero);
    document.addEventListener('visibilitychange', function () {
      if (document.hidden) { aturChip(false); }
    });
  }
})();
