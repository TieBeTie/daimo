function lineRanges(spec,count) {
  return String(spec).split(':')[0].split(',').flatMap(part=>{
    const m=/^(\d+)(?:-(\d+))?$/.exec(part.trim());if(!m)return [];
    const from=Number(m[1]),to=Number(m[2]||m[1]);
    return from>=1&&from<=count&&to>=from?[[from,Math.min(count,to)]]:[];
  });
}
function tokenRanges(text,pieces) {
  return pieces.flatMap(piece=>{
    if(!piece)return [];
    const escaped=piece.replace(/[.*+?^${}()|[\]\\]/g,'\\$&');
    const pattern=/^\w+$/.test(piece)?`(?<![\\w])${escaped}(?![\\w])`:escaped;
    return [...text.matchAll(new RegExp(pattern,'g'))].map(m=>[m.index,m.index+m[0].length]);
  });
}
module.exports={lineRanges,tokenRanges};
