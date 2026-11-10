// The documentation is read with screen readers, and in their focus mode
// arrow keys reach the page. mdBook's theme turns a bare Left or Right arrow
// into a jump to the previous or next page, which takes a reader away from
// where they were reading. This stops that one behaviour; arrows still
// scroll and move the caret, and the previous and next page links remain.
(function () {
  'use strict';
  window.addEventListener('keydown', function (event) {
    const arrow = event.key === 'ArrowLeft' || event.key === 'ArrowRight';
    const modified = event.altKey || event.ctrlKey || event.metaKey || event.shiftKey;
    if (arrow && !modified) {
      event.stopImmediatePropagation();
    }
  }, true);
})();
