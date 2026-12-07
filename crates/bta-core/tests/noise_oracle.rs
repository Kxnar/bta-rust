mod common;
use bta_core::{
    noise::{FractalNoise2D, ImprovedPerlinNoise, SimplexNoise},
    rng::JavaRandom,
};
use std::process::Command;
#[test]
fn pinned_java_parity() {
    let prism = common::prism();
    if !prism.exists() {
        println!("Prism directory absent; skipping Java oracle");
        return;
    }
    let jar = prism
        .join("libraries/net/betterthanadventure/bta-client/v8.0.1/bta-client-v8.0.1-client.jar");
    let tmp = common::TempDir::new();
    let src = tmp.0.join("Oracle.java");
    std::fs::write(&src,r#"
import net.minecraft.core.world.noise.*;
import java.util.Random;
class Oracle {
    static void emit(double v){System.out.printf("%016x%n",Double.doubleToRawLongBits(v));}
    public static void main(String[] args){
        for(long seed:new long[]{0,-123456789012345L}){
            ImprovedPerlinNoise[] p=ImprovedPerlinNoise.genOctaves(seed,3,2);
            SimplexNoise[] s=SimplexNoise.genOctaves(seed,3,2);
            FractalNoise2D<SimplexNoise> f=new FractalNoise2D<>(s);
            for(double[] q:new double[][]{{0,0,0},{-1,-2,-3},{0.125,-0.75,2.9},{123.4,5.6,-78.9},{2.7e9,-3.2e9,0.5}}){
                for(int i=0;i<3;i++){emit(p[i].getValue(q[0],q[1]));emit(p[i].getValue(q[0],q[1],q[2]));emit(s[i].getValue(q[0],q[1]));emit(s[i].getValue(q[0],q[1],q[2]));}emit(f.getValue(q[0],q[1]));
            }
            for(int[] n:new int[][]{{3,4,2},{2,1,3},{2,3,1}}){
                for(double v:p[0].addRegion(null,-2.1,3,4,n[0],n[1],n[2],0.43,0.17,0.28,0.62))emit(v);
                for(double v:s[0].addRegion(null,-2.1,3,4,n[0],n[1],n[2],0.43,0.17,0.28,0.62))emit(v);
            }
            for(double v:f.addRegion(null,2,-3,3,4,0.11,0.34,1.2))emit(v);
            Random r=new Random(seed);for(int i=0;i<1024;i++)emit(r.nextGaussian());
        }
    }
}"#).unwrap();
    let res = Command::new("java")
        .arg("-cp")
        .arg(jar)
        .arg(&src)
        .output()
        .unwrap();
    assert!(
        res.status.success(),
        "{}",
        String::from_utf8_lossy(&res.stderr)
    );
    let expected = String::from_utf8(res.stdout)
        .unwrap()
        .lines()
        .map(|s| u64::from_str_radix(s, 16).unwrap())
        .collect::<Vec<_>>();
    let mut actual = Vec::new();
    for seed in [0, -123456789012345] {
        let p = ImprovedPerlinNoise::gen_octaves(seed, 3, 2);
        let s = SimplexNoise::gen_octaves(seed, 3, 2);
        let f = FractalNoise2D::new(s.clone());
        for [x, y, z] in [
            [0., 0., 0.],
            [-1., -2., -3.],
            [0.125, -0.75, 2.9],
            [123.4, 5.6, -78.9],
            [2.7e9, -3.2e9, 0.5],
        ] {
            for i in 0..3 {
                actual.extend([
                    p[i].get_value_2d(x, y),
                    p[i].get_value_3d(x, y, z),
                    s[i].get_value_2d(x, y),
                    s[i].get_value_3d(x, y, z),
                ]);
            }
            actual.push(f.get_value_2d(x, y));
        }
        for n in [[3, 4, 2], [2, 1, 3], [2, 3, 1]] {
            let mut b = vec![0.; n.iter().product()];
            p[0].add_region_3d(&mut b, [-2.1, 3., 4.], n, [0.43, 0.17, 0.28], 0.62);
            actual.extend_from_slice(&b);
            s[0].add_region_3d(&mut b, [-2.1, 3., 4.], n, [0.43, 0.17, 0.28], 0.62);
            actual.extend(b);
        }
        let mut b = [0.; 12];
        f.add_region_2d(&mut b, [2., -3.], [3, 4], [0.11, 0.34], 1.2);
        actual.extend(b);
        let mut r = JavaRandom::new(seed);
        actual.extend((0..1024).map(|_| r.next_gaussian()));
    }
    assert_eq!(expected.len(), actual.len());
    for (i, (a, e)) in actual.iter().zip(expected).enumerate() {
        assert_eq!(
            a.to_bits(),
            e,
            "Java parity mismatch at sample {i}: {a} versus {}",
            f64::from_bits(e)
        );
    }
    println!(
        "Java oracle matched {} noise samples and 2048 Gaussian samples bit-for-bit.",
        actual.len() - 2048
    );
}
