let pending = false;

export const requestScrollToSelection = () => {
  pending = true;
};

export const takeScrollRequest = () => {
  const p = pending;
  pending = false;
  return p;
};
