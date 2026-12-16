export const largeItemCopy = {
  project: (name:string) => `Project · ${name}`,
  session: (name:string,others:number) => `Session · ${name}${others ? ` +${others}` : ""}`,
  sessions: (count:number) => `Recent session projects (${count})`,
  shown: (count:number) => count===1?"1 item shown":`${count} items shown`,
  pageCount: (count:bigint,kind:"file"|"directory",page:number) => {
    const noun=kind==="file"?"file":"folder";
    return `${count.toLocaleString("en-US")} ${noun}${count===1n?"":"s"} · Page ${page}`;
  },
};
