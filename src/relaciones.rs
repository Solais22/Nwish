//! Relaciones geométricas entre elementos (v0.65, R41/R42).
//!
//! Matemática implementada desde cero en este módulo, sin librerías
//! ni código existente (orden del usuario 2026-12-12): solape medido
//! IoU, contención, un grafo dirigido de relaciones entre elementos
//! (contiene / detrás de / pertenece a / después de) con detección de
//! contradicciones, y una confianza probabilística de correspondencia.
//! Son algoritmos conocidos escritos por nosotros, como el resto del
//! motor; ninguna dependencia externa nueva.
//!
//! Para qué: VERA comparaba elementos sueltos (posición, tamaño,
//! color) y contaba la contención como informe. Las capas y la
//! pertenencia son relaciones: qué texto vive dentro de qué figura o
//! panel, qué fondo debe ir detrás de qué texto, qué etiqueta
//! pertenece a qué gráfico. Este módulo es la vara con la que VERA
//! mide esas relaciones antes de que el motor las corrija.

/// Rectángulo en puntos (x, y esquina superior izquierda, y hacia
/// abajo, como el resto del motor).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub ancho: f32,
    pub alto: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, ancho: f32, alto: f32) -> Self {
        Rect {
            x,
            y,
            ancho: ancho.max(0.0),
            alto: alto.max(0.0),
        }
    }

    pub fn area(&self) -> f32 {
        self.ancho * self.alto
    }

    pub fn x1(&self) -> f32 {
        self.x + self.ancho
    }

    pub fn y1(&self) -> f32 {
        self.y + self.alto
    }

    pub fn centro(&self) -> (f32, f32) {
        (self.x + self.ancho / 2.0, self.y + self.alto / 2.0)
    }

    /// Rectángulo ampliado por un margen en cada lado (las etiquetas
    /// de una figura viven en su perímetro, no siempre dentro).
    pub fn ampliado(&self, mx: f32, my: f32) -> Rect {
        Rect::new(
            self.x - mx,
            self.y - my,
            self.ancho + 2.0 * mx,
            self.alto + 2.0 * my,
        )
    }

    /// Área de intersección con otro rectángulo (0 si no se tocan).
    pub fn interseccion(&self, otro: &Rect) -> f32 {
        let ix = (self.x1().min(otro.x1()) - self.x.max(otro.x)).max(0.0);
        let iy = (self.y1().min(otro.y1()) - self.y.max(otro.y)).max(0.0);
        ix * iy
    }

    /// IoU (intersección sobre unión): 1 si coinciden, 0 si no se
    /// tocan. Mide «es el mismo elemento» mejor que comparar lados
    /// sueltos: un panel representado como cuadro del mismo tamaño
    /// tiene IoU alto aunque su ancla sea relativa al párrafo.
    pub fn iou(&self, otro: &Rect) -> f32 {
        let inter = self.interseccion(otro);
        let union = self.area() + otro.area() - inter;
        if union <= 0.0 {
            0.0
        } else {
            (inter / union).clamp(0.0, 1.0)
        }
    }

    /// Contención: fracción del rectángulo MENOR que cae dentro del
    /// mayor (intersección / área menor). 1 si uno contiene al otro,
    /// aunque los tamaños difieran mucho (una etiqueta dentro de una
    /// figura grande: IoU bajo, contención 1).
    pub fn contencion(&self, otro: &Rect) -> f32 {
        let menor = self.area().min(otro.area());
        if menor <= 0.0 {
            0.0
        } else {
            (self.interseccion(otro) / menor).clamp(0.0, 1.0)
        }
    }

    /// ¿El punto cae dentro (con tolerancia en puntos)?
    pub fn contiene_punto(&self, px: f32, py: f32, tol: f32) -> bool {
        px >= self.x - tol && px <= self.x1() + tol && py >= self.y - tol && py <= self.y1() + tol
    }

    /// Distancia entre centros, en puntos.
    pub fn distancia_centros(&self, otro: &Rect) -> f32 {
        let (ax, ay) = self.centro();
        let (bx, by) = otro.centro();
        ((ax - bx) * (ax - bx) + (ay - by) * (ay - by)).sqrt()
    }
}

/// Confianza probabilística de una correspondencia (v0.65): función
/// logística propia sobre la evidencia geométrica. `solape` es IoU o
/// contención según la relación (0..1); `distancia_pt` es la
/// distancia entre centros. Devuelve 0..1: solape alto y distancia
/// corta → cerca de 1; sin solape y lejos → cerca de 0. El motor solo
/// corrige una relación cuando la confianza pasa el umbral; si no,
/// se abstiene y lo cuenta como límite (principio VERA: ambiguo no
/// se mueve).
pub fn confianza_correspondencia(solape: f32, distancia_pt: f32) -> f32 {
    // Pesos elegidos por medición en controles (v0.65): un solape de
    // 0,5 a distancia 0 da ~0,73; solape 1 da ~0,95; solape 0 a
    // 100 pt da ~0,02. La distancia penaliza suave (las etiquetas
    // del perímetro están lejos del centro de su figura).
    let z = -1.0 + 4.0 * solape.clamp(0.0, 1.0) - distancia_pt.max(0.0) / 60.0;
    1.0 / (1.0 + (-z).exp())
}

/// Clase de relación entre dos elementos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Relacion {
    /// A contiene a B (el texto vive dentro del panel/figura).
    Contiene,
    /// A va detrás de B en capas (fondo detrás del texto).
    DetrasDe,
    /// A pertenece a B (la etiqueta es de esa figura).
    PerteneceA,
    /// A va después de B en orden de documento/lectura.
    DespuesDe,
}

/// Grafo dirigido de relaciones entre elementos, identificados por
/// índice de nodo. Implementación propia: lista de aristas con
/// confianza, sin dependencias.
#[derive(Debug, Default)]
pub struct GrafoRelaciones {
    pub nodos: usize,
    aristas: Vec<(usize, usize, Relacion, f32)>,
}

impl GrafoRelaciones {
    pub fn new() -> Self {
        GrafoRelaciones {
            nodos: 0,
            aristas: Vec::new(),
        }
    }

    /// Añade un nodo y devuelve su índice.
    pub fn nodo(&mut self) -> usize {
        let i = self.nodos;
        self.nodos += 1;
        i
    }

    /// Registra una relación con su confianza (0..1). Duplicadas se
    /// quedan con la confianza mayor.
    pub fn relacion(&mut self, de: usize, a: usize, clase: Relacion, confianza: f32) {
        if de == a {
            return;
        }
        for e in self.aristas.iter_mut() {
            if e.0 == de && e.1 == a && e.2 == clase {
                e.3 = e.3.max(confianza);
                return;
            }
        }
        self.aristas.push((de, a, clase, confianza));
    }

    pub fn aristas(&self) -> &[(usize, usize, Relacion, f32)] {
        &self.aristas
    }

    /// Destinos de una relación desde un nodo.
    pub fn destinos(&self, de: usize, clase: Relacion) -> Vec<usize> {
        self.aristas
            .iter()
            .filter(|e| e.0 == de && e.2 == clase)
            .map(|e| e.1)
            .collect()
    }

    /// ¿Hay camino de `de` a `a` siguiendo relaciones de una clase?
    /// Búsqueda en profundidad propia, iterativa.
    pub fn hay_camino(&self, de: usize, a: usize, clase: Relacion) -> bool {
        let mut vistos = vec![false; self.nodos];
        let mut pila = vec![de];
        while let Some(n) = pila.pop() {
            if n == a && n != de {
                return true;
            }
            if n >= self.nodos || vistos[n] {
                continue;
            }
            vistos[n] = true;
            for e in &self.aristas {
                if e.0 == n && e.2 == clase && !vistos[e.1] {
                    if e.1 == a {
                        return true;
                    }
                    pila.push(e.1);
                }
            }
        }
        false
    }

    /// Contradicciones del grafo: relaciones que no pueden ser
    /// verdad a la vez. Devuelve descripciones cortas; el motor no
    /// corrige sobre un nodo en contradicción (se abstiene).
    /// - Ciclo en DetrasDe o DespuesDe (A detrás de B y B detrás de
    ///   A, directo o por camino): el orden de capas/lectura no
    ///   existe.
    /// - Ciclo en Contiene (A contiene a B y B contiene a A con
    ///   tamaños distintos en el PDF no puede pasar; si pasa, la
    ///   medición está mal).
    /// - Pertenencia doble: un elemento pertenece a dos figuras
    ///   distintas (etiqueta entre dos gráficos: ambiguo).
    pub fn contradicciones(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for clase in [Relacion::DetrasDe, Relacion::DespuesDe, Relacion::Contiene] {
            for &(de, a, c, _) in &self.aristas {
                if c == clase && de < a && self.hay_camino(a, de, clase) {
                    out.push(format!(
                        "ciclo {:?} entre {} y {}",
                        clase, de, a
                    ));
                }
            }
        }
        for n in 0..self.nodos {
            let destinos = self.destinos(n, Relacion::PerteneceA);
            if destinos.len() > 1 {
                out.push(format!(
                    "pertenencia doble: {} pertenece a {:?}",
                    n, destinos
                ));
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// Nodos que participan en alguna contradicción (para abstenerse
    /// de corregirlos).
    pub fn nodos_en_contradiccion(&self) -> Vec<bool> {
        let mut mal = vec![false; self.nodos];
        for clase in [Relacion::DetrasDe, Relacion::DespuesDe, Relacion::Contiene] {
            for &(de, a, c, _) in &self.aristas {
                if c == clase && self.hay_camino(a, de, clase) {
                    mal[de] = true;
                    mal[a] = true;
                }
            }
        }
        for n in 0..self.nodos {
            if self.destinos(n, Relacion::PerteneceA).len() > 1 {
                mal[n] = true;
            }
        }
        mal
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn iou_y_contencion() {
        let a = Rect::new(0.0, 0.0, 100.0, 100.0);
        let igual = Rect::new(0.0, 0.0, 100.0, 100.0);
        assert!((a.iou(&igual) - 1.0).abs() < 0.001);
        let mitad = Rect::new(50.0, 0.0, 100.0, 100.0);
        // Intersección 50×100, unión 15000 → IoU 1/3; contención 0,5.
        assert!((a.iou(&mitad) - 1.0 / 3.0).abs() < 0.001);
        assert!((a.contencion(&mitad) - 0.5).abs() < 0.001);
        let etiqueta = Rect::new(10.0, 10.0, 20.0, 8.0);
        assert!((a.contencion(&etiqueta) - 1.0).abs() < 0.001);
        assert!(a.iou(&etiqueta) < 0.05);
        let lejos = Rect::new(500.0, 500.0, 10.0, 10.0);
        assert_eq!(a.iou(&lejos), 0.0);
        assert_eq!(a.contencion(&lejos), 0.0);
    }

    #[test]
    fn confianza_crece_con_solape_y_decrece_con_distancia() {
        assert!(confianza_correspondencia(1.0, 0.0) > 0.9);
        assert!(confianza_correspondencia(0.5, 0.0) > 0.65);
        assert!(confianza_correspondencia(0.0, 100.0) < 0.1);
        assert!(
            confianza_correspondencia(0.8, 10.0) > confianza_correspondencia(0.8, 80.0)
        );
    }

    #[test]
    fn grafo_detecta_ciclo_de_capas_y_pertenencia_doble() {
        let mut g = GrafoRelaciones::new();
        let fondo = g.nodo();
        let texto = g.nodo();
        let etiqueta = g.nodo();
        let fig1 = g.nodo();
        let fig2 = g.nodo();
        g.relacion(fondo, texto, Relacion::DetrasDe, 0.9);
        g.relacion(texto, fondo, Relacion::DetrasDe, 0.8);
        g.relacion(etiqueta, fig1, Relacion::PerteneceA, 0.9);
        g.relacion(etiqueta, fig2, Relacion::PerteneceA, 0.7);
        let contra = g.contradicciones();
        assert_eq!(contra.len(), 2, "{:?}", contra);
        let mal = g.nodos_en_contradiccion();
        assert!(mal[fondo] && mal[texto] && mal[etiqueta]);
        assert!(!mal[fig1]);
    }

    #[test]
    fn grafo_sin_contradiccion() {
        let mut g = GrafoRelaciones::new();
        let panel = g.nodo();
        let linea = g.nodo();
        let figura = g.nodo();
        g.relacion(panel, linea, Relacion::Contiene, 0.95);
        g.relacion(panel, linea, Relacion::DetrasDe, 0.95);
        g.relacion(linea, figura, Relacion::PerteneceA, 0.9);
        assert!(g.contradicciones().is_empty());
        assert!(g.hay_camino(panel, linea, Relacion::Contiene));
        assert!(!g.hay_camino(linea, panel, Relacion::Contiene));
    }
}
