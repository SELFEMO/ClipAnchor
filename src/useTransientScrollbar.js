import { useCallback, useEffect, useState } from 'react';

export function useTransientScrollbar(externalRef = null, hideDelay = 720) {
  const [element, setElement] = useState(null);
  const bindElement = useCallback((node) => {
    if (externalRef) externalRef.current = node;
    setElement(node);
  }, [externalRef]);

  useEffect(() => {
    if (!element) return undefined;
    let timer = 0;
    function revealDuringScroll() {
      element.classList.add('is-scrolling');
      window.clearTimeout(timer);
      // 只在真实 scroll 事件后短暂显示滚动条，是为了避免鼠标进入内容区就出现视觉噪声。
      // Reveal the scrollbar briefly only after a real scroll event so merely entering the content area does not add visual noise.
      timer = window.setTimeout(() => element.classList.remove('is-scrolling'), hideDelay);
    }
    element.addEventListener('scroll', revealDuringScroll, { passive: true });
    return () => {
      window.clearTimeout(timer);
      element.classList.remove('is-scrolling');
      element.removeEventListener('scroll', revealDuringScroll);
    };
  }, [element, hideDelay]);

  return bindElement;
}
