#![allow(dead_code)]
// Replace only the helper and its call with the original scratch patch. Simulate
// value flow on every branch-choice sequence of every accepted five-node CFG.
use V::*;
use Term::*;
use crate::Bin::*;
use Op::*;
#[derive(Clone,Copy,PartialEq,Eq,Debug)]enum V{Inst(u32),Guard(usize),C(u32)}
#[derive(Clone,Copy)]enum Term{Br(usize),CondBr(V,usize,usize),Ret}
#[derive(Clone,Copy)]enum Bin{And,LShr}
#[derive(Clone)]enum Op{Bin(Bin,V,V),Select(V,V,V),Call(u32,Vec<V>),Cmp(u8,V,V),Phi(Vec<(V,usize)>)}
#[derive(Clone)]struct Ins{op:Op}
#[derive(Clone)]struct Block{body:Vec<u32>,phis:Vec<u32>,term:Option<Term>}
#[derive(Clone)]struct Func{name:&'static str}
#[derive(Clone)]struct Module{insts:Vec<Ins>,blocks:Vec<Block>,funcs:Vec<Func>}
impl Module{
fn term(&self,b:usize)->Option<Term>{self.blocks[b].term}
fn terminate(&mut self,b:usize,t:Term){self.blocks[b].term=Some(t)}
fn successors(&self,b:usize)->Vec<usize>{match self.term(b){Some(Br(t))=>vec![t],Some(CondBr(_,t,f))=>vec![t,f],_=>vec![]}}
fn type_of(&self,_:V)->u32{32}
fn i32(&self,n:u32)->V{C(n)}
fn int_k(&self,v:V)->Option<(u32,u64)>{if let C(n)=v {Some((32,n as u64))}else{None}}
fn select(&mut self,b:usize,g:V,t:V,f:V)->V{let i=self.insts.len()as u32;self.insts.push(Ins{op:Select(g,t,f)});self.blocks[b].body.push(i);Inst(i)}
fn phi(&mut self,b:usize,_:u32)->V{let i=self.insts.len()as u32;self.insts.push(Ins{op:Phi(vec![])});self.blocks[b].phis.push(i);Inst(i)}
fn set_phi(&mut self,v:V,args:Vec<(V,usize)>){let Inst(i)=v else{panic!()}; self.insts[i as usize].op=Phi(args)}
// HELPER
fn execute(&self,flags:u32)->(u32,[u32;3]){
 let mut reg=[None;32];
 let mut writes=0;let mut result=[0;3]; let (mut prev,mut b)=(99,0);
 for _ in 0..5{
 let block=&self.blocks[b];
 for &i in block.phis.iter().chain(&block.body){
  let read=|v:V|match v{Inst(i)=>reg[i as usize].unwrap(),Guard(i)=>(flags>>i)&1,C(n)=>n};
  reg[i as usize]=Some(match &self.insts[i as usize].op{
   Bin(And,x,y)=>read(*x)&read(*y), Bin(LShr,x,y)=>read(*x)>>read(*y),
   Cmp(_,a,b)=>(read(*a)!=read(*b))as u32, Select(g,t,f)=>read(if read(*g)==1{*t}else{*f}),
   Phi(vals)=>read(vals.iter().find(|(_,b)|*b==prev).unwrap().0),
   Call(_,args)=>{writes+=1;result=[read(args[2]),read(args[3]),read(args[4])];0}
  });
 }
 prev=b;
 b=match block.term.unwrap(){Br(t)=>t,CondBr(Guard(g),t,f)=>if flags>>g&1==1{t}else{f},Ret=>return (writes,result),_=>panic!()};
 }
 panic!("accepted cycle")
}
fn apply(&mut self){/* CALL */}
}
fn main(){
 let mut m=Module{
 funcs:vec![Func{name:"dx.op.emitIndices"}],
 blocks:(0..5).map(|_|Block{body:vec![],phis:vec![],term:Some(Ret)}).collect(),
 insts:vec![
  Call(0,vec![C(169),C(123),C(0),C(0),C(0)]),
  Bin(And,C(0x200400),C(0x80000000)),Cmp(33,Inst(1),C(0)),Select(Inst(2),C(0),C(0x200400)),
  Bin(LShr,Inst(3),C(0)),Bin(And,Inst(4),C(511)),Bin(LShr,Inst(3),C(10)),Bin(And,Inst(6),C(511)),
  Bin(LShr,Inst(3),C(20)),Bin(And,Inst(8),C(511)),Call(0,vec![C(169),C(123),Inst(5),Inst(7),Inst(9)])
 ].into_iter().map(|op|Ins{op}).collect()
 };
 m.blocks[0].body.push(0);m.blocks[1].body.extend(1..=10);
 let mut choices=vec![None,Some(Ret)];
 for t in 0..5{
  choices.push(Some(Br(t)));
  for f in t..5{choices.push(Some(CondBr(Guard(0),t,f)))}
 }
 let n=choices.len().pow(4);let mut accept=0;
 for v in 0..n{
  for i in 0..4{
   let t=choices[(v/choices.len().pow(i as u32))%choices.len()];
   m.blocks[i].term=match t{Some(CondBr(_,t,f))=>Some(CondBr(Guard(i),t,f)),_=>t};
  }
  let mut after=m.clone();after.apply();
  if after.blocks[0].body.contains(&0){continue}
  accept+=1;
  for flags in 0..16{
   let (w,before)=m.execute(flags);
   assert!(w==1||w==2);
   assert_eq!(after.execute(flags),(1,before));
  }
  for i in 0..5{let mut bad=m.clone();bad.blocks[i].body.push(0);bad.apply();assert!(bad.blocks[0].body.contains(&0))}
 }
 assert!(accept>0);
 println!("{} CFGs, {} accepted, {} paths matched, {} extra-writer rejections",n,accept,accept*16,accept*5);
}
