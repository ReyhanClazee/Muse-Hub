'use strict';

/* Tab pratinjau saja. Scroll native penuh, tanpa library animasi:
   konten langsung tampil di semua perangkat, tidak ada kerja per frame. */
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
