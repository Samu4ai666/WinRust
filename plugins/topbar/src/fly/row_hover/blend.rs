// Windows ARM64 provides NEON. Compute round(p/255) exactly for p in 0..=65025.
// The caller supplies three distinct BGRX surfaces with the same stride and
// bounds-checked rows. Unaligned loads are allowed; never read past a row.
#[cfg(all(target_arch="aarch64",target_feature="neon"))]
pub(super) unsafe fn mix_scanlines(c:*const u8,h:*const u8,d:*mut u8,stride:usize,width:usize,height:usize,alpha:u8){
    use std::arch::aarch64::*;
    let a=vdup_n_u8(alpha);
    let b=vdup_n_u8(255-alpha);
    let bias=vdupq_n_u16(128);
    let blend=|x,y|{
        let p=vmlal_u8(vmull_u8(x,b),y,a);
        let q=vaddq_u16(p,bias);
        vaddhn_u16(q,vshrq_n_u16::<8>(q))
    };
    for row in 0..height {
        let start=row*stride;
        let mut j=0;
        while j+16<=width {
            let i=start+j;
            let x=vld1q_u8(c.add(i));
            let y=vld1q_u8(h.add(i));
            let lo=blend(vget_low_u8(x),vget_low_u8(y));
            let hi=blend(vget_high_u8(x),vget_high_u8(y));
            vst1q_u8(d.add(i),vcombine_u8(lo,hi));
            j+=16;
        }
        for i in start+j..start+width {
            *d.add(i)=((*c.add(i) as u16*(255-alpha as u16)+*h.add(i) as u16*alpha as u16+127)/255) as u8;
        }
    }
}
// x86-64 guarantees SSE2. Only enter the wider kernel after runtime detection.
#[cfg(target_arch="x86_64")]
pub(super) unsafe fn mix_scanlines(c:*const u8,h:*const u8,d:*mut u8,stride:usize,width:usize,height:usize,alpha:u8){
    if is_x86_feature_detected!("avx2"){
        mix_avx2(c,h,d,stride,width,height,alpha);
    }else{
        mix_sse2(c,h,d,stride,width,height,alpha);
    }
}
// Blend BGRX bytes with rounded division by 255, matching GDI constant alpha.
#[cfg(target_arch="x86_64")]
#[target_feature(enable="avx2")]
unsafe fn mix_avx2(c:*const u8,h:*const u8,d:*mut u8,stride:usize,width:usize,height:usize,alpha:u8){
    use std::arch::x86_64::*;
    let a=_mm256_set1_epi16(alpha as i16);
    let b=_mm256_set1_epi16(255-alpha as i16);
    let zero=_mm256_setzero_si256();
    let blend=|x,y|{
        let p=_mm256_add_epi16(_mm256_mullo_epi16(x,b),_mm256_mullo_epi16(y,a));
        _mm256_mulhi_epu16(_mm256_add_epi16(p,_mm256_set1_epi16(128)),_mm256_set1_epi16(257))
    };
    for row in 0..height {
        let start=row*stride;
        let mut j=0;
        while j+32<=width {
            let i=start+j;
            let x=_mm256_loadu_si256(c.add(i).cast());
            let y=_mm256_loadu_si256(h.add(i).cast());
            let lo=blend(_mm256_unpacklo_epi8(x,zero),_mm256_unpacklo_epi8(y,zero));
            let hi=blend(_mm256_unpackhi_epi8(x,zero),_mm256_unpackhi_epi8(y,zero));
            _mm256_storeu_si256(d.add(i).cast(),_mm256_packus_epi16(lo,hi));
            j+=32;
        }
        for i in start+j..start+width {
            *d.add(i)=((*c.add(i) as u16*(255-alpha as u16)+*h.add(i) as u16*alpha as u16+127)/255) as u8;
        }
    }
}
// Blend BGRX bytes with rounded division by 255, matching GDI constant alpha.
#[cfg(target_arch="x86_64")]
#[target_feature(enable="sse2")]
unsafe fn mix_sse2(c:*const u8,h:*const u8,d:*mut u8,stride:usize,width:usize,height:usize,alpha:u8){
    use std::arch::x86_64::*;
    let a=_mm_set1_epi16(alpha as i16);
    let b=_mm_set1_epi16(255-alpha as i16);
    let zero=_mm_setzero_si128();
    let blend=|x,y|{
        let p=_mm_add_epi16(_mm_mullo_epi16(x,b),_mm_mullo_epi16(y,a));
        _mm_mulhi_epu16(_mm_add_epi16(p,_mm_set1_epi16(128)),_mm_set1_epi16(257))
    };
    for row in 0..height {
        let start=row*stride;
        let mut j=0;
        while j+16<=width {
            let i=start+j;
            let x=_mm_loadu_si128(c.add(i).cast());
            let y=_mm_loadu_si128(h.add(i).cast());
            let lo=blend(_mm_unpacklo_epi8(x,zero),_mm_unpacklo_epi8(y,zero));
            let hi=blend(_mm_unpackhi_epi8(x,zero),_mm_unpackhi_epi8(y,zero));
            _mm_storeu_si128(d.add(i).cast(),_mm_packus_epi16(lo,hi));
            j+=16;
        }
        for i in start+j..start+width {
            *d.add(i)=((*c.add(i) as u16*(255-alpha as u16)+*h.add(i) as u16*alpha as u16+127)/255) as u8;
        }
    }
}
#[cfg(any(target_arch="x86_64",all(target_arch="aarch64",target_feature="neon")))]
#[test]
fn blend_matches_rounding_and_preserves_edges(){
    #[cfg(target_arch="x86_64")] let mut baseline=[77u8;512];
    let c:Vec<u8>=(0..512).map(|i|(i*37) as u8).collect();
    let h:Vec<u8>=(0..512).map(|i|(i*103+13) as u8).collect();
    let mut dst=[77u8;512];
    for a in 0..=255u8{
        unsafe{mix_scanlines(c.as_ptr().add(4),h.as_ptr().add(4),dst.as_mut_ptr().add(4),128,108,4,a);}
        #[cfg(target_arch="x86_64")] unsafe{mix_sse2(c.as_ptr().add(4),h.as_ptr().add(4),baseline.as_mut_ptr().add(4),128,108,4,a);}
        #[cfg(target_arch="x86_64")] assert_eq!(baseline,dst);
        for i in 0..512{
            let expected=if (4..112).contains(&(i%128)){
                ((c[i] as u32*(255-a as u32)+h[i] as u32*a as u32+127)/255) as u8
            }else{77};
            assert_eq!(dst[i],expected);
        }
    }
}
