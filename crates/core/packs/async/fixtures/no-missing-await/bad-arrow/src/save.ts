const save = async (name: string) => {
  await fetch(`/save/${name}`);
};

export function rename(name: string) {
  save(name);
}
