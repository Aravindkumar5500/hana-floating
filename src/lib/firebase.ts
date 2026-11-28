// Import the functions you need from the SDKs you need
import { initializeApp } from "firebase/app";
import { getAnalytics, isSupported, type Analytics } from "firebase/analytics";
import { getAuth } from "firebase/auth";
// TODO: Add SDKs for Firebase products that you want to use
// https://firebase.google.com/docs/web/setup#available-libraries

// Your web app's Firebase configuration
// For Firebase JS SDK v7.20.0 and later, measurementId is optional
export const firebaseConfig = {
  apiKey: "AIzaSyCtSnMKDyywuMGRgjTAOSuAqqUwhG6sTSY",
  authDomain: "devops-lab-learning.firebaseapp.com",
  projectId: "devops-lab-learning",
  storageBucket: "devops-lab-learning.firebasestorage.app",
  messagingSenderId: "84594028851",
  appId: "1:84594028851:web:8f194a20971b7af7218e46",
  measurementId: "G-Z6B89J0NYY"
};

// Initialize Firebase
export const app = initializeApp(firebaseConfig);
export const auth = getAuth(app);

// Initialize Analytics conditionally (safely handles environments like Tauri desktop webviews)
export let analytics: Analytics | null = null;
if (typeof window !== "undefined") {
  isSupported().then((supported) => {
    if (supported) {
      analytics = getAnalytics(app);
      console.log("[Firebase] Analytics initialized successfully");
    } else {
      console.log("[Firebase] Analytics is not supported in this environment");
    }
  }).catch((err) => {
    console.warn("[Firebase] Analytics initialization error:", err);
  });
}

