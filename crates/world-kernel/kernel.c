// Mathematics & entry points of the graphics card: see `world-render/src/kernel.rs` for what they run.
typedef unsigned u32; typedef unsigned long long u64;
#define FN __attribute__((used)) 
#define IN static inline __attribute__((always_inline))
__attribute__((address_space(1),used)) volatile u32 wf_miss[8]={0}; __attribute__((address_space(1),used)) u64 wf_tables[8]={0};
__attribute__((address_space(1),used)) u64 wf_keys[8][256]={{0}};
// Bench of the tile being worked out, the same for a whole group of threads
__attribute__((address_space(3),loader_uninitialized)) static u32 wf_bench;
FN void wf_missing(u64 key){ u32 b=wf_bench&7, n=__atomic_fetch_add(&wf_miss[b],1,__ATOMIC_RELAXED); if(n<256) wf_keys[b][n]=key; }
FN u64 wf_table(u32 k){ return wf_tables[k&7]; }
FN __attribute__((noreturn)) void wf_trap(void){ __builtin_trap(); }
// ---- maths, in double precision so that results round like those of the processor
IN double bitsd(u64 u){ union{u64 u;double d;}v; v.u=u; return v.d; } IN u64 dbits(double d){ union{u64 u;double d;}v; v.d=d; return v.u; }
IN double fl(double x){ return __builtin_floor(x); }
IN double fma_(double a,double b,double c){ return __builtin_fma(a,b,c); }
static double explike(double x){ // e^x
  double k=fl(x*1.4426950408889634+0.5); double r=fma_(k,-6.93147180369123816490e-01,x); r=fma_(k,-1.90821492927058770002e-10,r);
  double p=1.0/39916800; p=fma_(p,r,1.0/3628800); p=fma_(p,r,1.0/362880); p=fma_(p,r,1.0/40320); p=fma_(p,r,1.0/5040); p=fma_(p,r,1.0/720); p=fma_(p,r,1.0/120); p=fma_(p,r,1.0/24); p=fma_(p,r,1.0/6); p=fma_(p,r,0.5); p=fma_(p,r,1.0); p=fma_(p,r,1.0);
  int e=(int)k; if(e<-1000) return 0.0; if(e>1000) return __builtin_inf(); return p*bitsd((u64)(e+1023)<<52); }
static double loglike(double x){ // ln x, x>0 normal
  u64 u=dbits(x); int e=(int)(u>>52)-1023; double m=bitsd((u&0xFFFFFFFFFFFFFULL)|0x3FF0000000000000ULL); if(m>1.4142135623730951){m*=0.5;e++;}
  double s=(m-1.0)/(m+1.0), z=s*s; double p=1.0/21; p=fma_(p,z,1.0/19); p=fma_(p,z,1.0/17); p=fma_(p,z,1.0/15); p=fma_(p,z,1.0/13); p=fma_(p,z,1.0/11); p=fma_(p,z,1.0/9); p=fma_(p,z,1.0/7); p=fma_(p,z,1.0/5); p=fma_(p,z,1.0/3); p=fma_(p,z,1.0);
  return fma_((double)e,0.6931471805599453,2.0*s*p); }
FN float wf_expf(float x){ if(x!=x) return x; if(x>89.f) return __builtin_inff(); if(x<-104.f) return 0.f; return (float)explike(x); }
FN float wf_exp2f(float x){ if(x!=x) return x; if(x>=128.f) return __builtin_inff(); if(x<-150.f) return 0.f; return (float)explike((double)x*0.6931471805599453); }
FN float wf_logf(float x){ if(x!=x||x<0.f) return __builtin_nanf(""); if(x==0.f) return -__builtin_inff(); if(x==__builtin_inff()) return x; return (float)loglike(x); }
FN float wf_log2f(float x){ if(x!=x||x<0.f) return __builtin_nanf(""); if(x==0.f) return -__builtin_inff(); if(x==__builtin_inff()) return x; return (float)(loglike(x)*1.4426950408889634); }
FN float wf_powf(float x,float y){ if(y==0.f||x==1.f) return 1.f; if(x!=x||y!=y) return x+y; double sg=1.0; if(x<0.f){ if(y!=__builtin_floorf(y)) return __builtin_nanf(""); if(__builtin_floorf(y*0.5f)*2.f!=y) sg=-1.0; x=-x; }
  if(x==0.f) return (float)(sg*(y>0.f?0.0:__builtin_inf())); if(x==__builtin_inff()) return y>0.f?(float)sg*x:0.f; double e=(double)y*loglike(x); if(e>100.0) return (float)sg*__builtin_inff(); if(e<-110.0) return 0.f; return (float)(sg*explike(e)); }
FN float wf_powif(float x,int n){ u32 m=n<0?-(u32)n:(u32)n; float r=1.f; while(m){ if(m&1) r*=x; m>>=1; if(m) x*=x; } return n<0?1.f/r:r; }
IN void sc(double x,double*s,double*c,int*q){ double k=fl(x*0.6366197723675814+0.5); double r=fma_(k,-1.5707963267341256,x); r=fma_(k,-6.077100506506192e-11,r); double z=r*r;
  double p=-1.0/1307674368000.0; p=fma_(p,z,1.0/6227020800.0); p=fma_(p,z,-1.0/39916800); p=fma_(p,z,1.0/362880); p=fma_(p,z,-1.0/5040); p=fma_(p,z,1.0/120); p=fma_(p,z,-1.0/6); *s=fma_(p*z,r,r);
  p=1.0/20922789888000.0; p=fma_(p,z,-1.0/87178291200.0); p=fma_(p,z,1.0/479001600.0); p=fma_(p,z,-1.0/3628800); p=fma_(p,z,1.0/40320); p=fma_(p,z,-1.0/720); p=fma_(p,z,1.0/24); p=fma_(p,z,-0.5); *c=fma_(p,z,1.0); *q=(int)k&3; }
FN double wf_sin(double x){ double s,c;int q; sc(x,&s,&c,&q); double v=(q&1)?c:s; return (q&2)?-v:v; }
FN double wf_cos(double x){ double s,c;int q; sc(x,&s,&c,&q); double v=(q&1)?s:c; return ((q+1)&2)?-v:v; }
FN float wf_sinf(float x){ return (float)wf_sin(x); } FN float wf_cosf(float x){ return (float)wf_cos(x); } FN float wf_tanf(float x){ return (float)(wf_sin(x)/wf_cos(x)); }
static double atn(double x){ // |x|<=1
  double b=0.0; double a=x<0?-x:x; if(a>0.41421356237309503){ a=(a-1.0)/(a+1.0); b=0.7853981633974483; } double z=a*a; double p=-1.0/35; for(int n=33;n>=1;n-=2) p=fma_(p,z,((n&2)?-1.0:1.0)/n); p=b+a*p; return x<0?-p:p; }
FN double wf_atan2(double y,double x){ const double PI=3.141592653589793; if(x==0.0&&y==0.0) return 0.0; double ax=x<0?-x:x, ay=y<0?-y:y; double r= ax>=ay? atn(ay/ax) : 1.5707963267948966-atn(ax/ay); if(x<0) r=PI-r; return y<0?-r:r; }
FN float wf_atan2f(float y,float x){ return (float)wf_atan2(y,x); }
FN float wf_asinf(float x){ double d=x; return (float)wf_atan2(d,__builtin_sqrt(1.0-d*d)); } FN float wf_acosf(float x){ double d=x; return (float)wf_atan2(__builtin_sqrt(1.0-d*d),d); }
FN float wf_hypotf(float x,float y){ return (float)__builtin_sqrt((double)x*x+(double)y*y); }
FN float wf_fmodf(float x,float y){ double a=x<0?-(double)x:x,b=y<0?-(double)y:y; double r=a-b*__builtin_trunc(a/b); if(r<0) r+=b; if(r>=b) r-=b; return (float)(x<0?-r:r); }
FN float wf_tanhf(float x){ if(x>20.f) return 1.f; if(x<-20.f) return -1.f; double e=explike(2.0*(double)x); return (float)((e-1.0)/(e+1.0)); }
// Groups of 128 threads take blocks of 16 x 8 points of a square: neighbors do the same work.
#define ENTRY(k) extern void wf_##k(const void*,int); __attribute__((nvptx_kernel)) void k(const void*job,int n,int w,int b){ wf_bench=b; int g=__nvvm_read_ptx_sreg_ctaid_x(), t=__nvvm_read_ptx_sreg_tid_x(), i; \
  if(w>0){ int across=(w+15)/16, x=g%across*16+t%16, y=g/across*8+t/16; if(x>=w) return; i=y*w+x; } else i=g*128+t; if(i<n) wf_##k(job,i); }
#include "entries.h"
