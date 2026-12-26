export const largeItemCopy = {
  roots:"All folders",
  browse:"Browse subfolders",
  hierarchy:"Each folder includes its contents. Browse subfolders to see the next level. Totals count only the matching folders at this level.",
  folderTotal:(size:string)=>size+" · Matching folders at this level",
  noChildren:"No subfolders match this size and search.",
  fileHint:"Bars compare file sizes on this page.",
  project: (name:string) => `Project · ${name}`,
  session: (name:string,others:number) => `Session · ${name}${others ? ` +${others}` : ""}`,
  sessions: (count:number) => `Recent session projects (${count})`,
  shown: (count:number) => count===1?"1 item shown":`${count} items shown`,
  pageCount: (count:bigint,kind:"file"|"directory",page:number) => {
    const noun=kind==="file"?"file":"folder";
    return `${count.toLocaleString("en-US")} ${noun}${count===1n?"":"s"} · Page ${page}`;
  },
};
